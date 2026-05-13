// Reusable Playwright runtime harness for the antiinterview T2 (Desktop
// Runtime E2E) suite. Spawns Vite, launches the real anti-interview binary
// built with `--features e2e-harness`, attaches Playwright via CDP, and
// exposes typed accessors for the e2e_* control-plane commands.
//
// Test isolation model — important caveats:
//
//   1. **Per-test process restart is the primary isolation mechanism.**
//      `e2e_reset_runtime_state` clears mutable InnerState fields (audio
//      rounds, screenshot, counters, hints, stage, cancel/solving flags),
//      but it CANNOT reset the process-wide OnceCell-backed mock providers
//      (`MOCK_LLM` / `MOCK_ASR`) since OnceCell is write-once until process
//      death. Each `launchHarness()` spawns a fresh binary so those slots
//      reset naturally. If a future caller reuses one harness across many
//      tests, mock provider script state from a previous test will leak
//      into the next — call `setMockLlmProvider([])` between scenarios.
//
//   2. **Commands invoked via __TAURI_INTERNALS__.invoke('xxx', args) are
//      equivalent to the production frontend's bindings.ts path.** Tests
//      sometimes go this route (e.g. `set_config`) when electronAPI's
//      tauri-adapter doesn't expose a wrapper. That's a thin convenience
//      shim; both paths funnel into the same Tauri IPC channel.
//
// Usage:
//   import { test, expect } from '@playwright/test';
//   import { launchHarness } from '../harness/binary';
//
//   test('capture lands at Captured stage', async () => {
//     const h = await launchHarness();
//     try {
//       await h.api.resetRuntimeState();
//       await h.page.evaluate(() => window.electronAPI.capture());
//       const snap = await h.api.stateSnapshot();
//       expect(snap.stage).toBe('captured');
//     } finally {
//       await h.shutdown();
//     }
//   });
//
// Cross-platform notes:
//   * Windows uses WebView2's `--remote-debugging-port` env var. Tested.
//   * macOS WKWebView does NOT expose CDP. The harness throws a useful error
//     on darwin until a Safari-WebInspector adapter is wired up. Mac-runtime
//     tests fall back to checking state via control-plane commands invoked
//     from a separate process — see tests/runtime/macos/README.md (TODO).

import { spawn, ChildProcess } from 'node:child_process';
import { chromium, Browser, Page } from '@playwright/test';
import { setTimeout as sleep } from 'node:timers/promises';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const SRC_UI = path.resolve(HERE, '..', '..', '..');
const REPO_ROOT = path.resolve(SRC_UI, '..');
const BIN_NAME = process.platform === 'win32' ? 'anti-interview.exe' : 'anti-interview';
const DEFAULT_BIN = path.join(REPO_ROOT, 'target', 'debug', BIN_NAME);
const DEFAULT_CDP_PORT = Number(process.env.E2E_CDP_PORT ?? 9223);
const VITE_PORT = 5174;

// Type mirrored from src-tauri/src/e2e/snapshot.rs::StateSnapshot.
// Kept hand-written to avoid coupling tests to the e2e bindings.ts file
// (which is generated via `cargo run --bin export-bindings --features
// e2e-harness` and not committed).
export interface StateSnapshot {
  stage: 'idle' | 'captured' | 'thinking' | 'result' | 'complete' | 'audio' | 'settings';
  audio_active: boolean;
  visible: boolean;
  opacity: number;
  hints: string;
  code_language: string;
  max_history_rounds: number;
  last_screenshot_size: number;
  audio_rounds_count: number;
  round_counter: number;
  solve_counter: number;
  solving_flag: boolean;
  cancel_flag: boolean;
}

export interface WindowSnapshot {
  logical_width: number;
  logical_height: number;
  outer_x: number;
  outer_y: number;
  win_ex_style: number;
  display_affinity_excluded: boolean;
  /** Windows: WS_EX_TOPMOST bit currently applied. */
  is_topmost: boolean;
  mac_real_panel_alive: boolean;
  mac_panel_level: number;
  /** macOS: raw NSWindowCollectionBehavior bitmask. Use NSCollectionBehavior.* below. */
  mac_panel_collection_behavior: number;
  /** macOS: result of [panel isVisible]. */
  mac_panel_visible: boolean;
  focusable: boolean;
  ignore_cursor: boolean;
  window_alpha: number;
}

/** Selected NSWindowCollectionBehavior bits. */
export const NSCollectionBehavior = {
  CanJoinAllSpaces: 0x1,
  Stationary: 0x10,
  FullScreenAuxiliary: 0x100,
  IgnoresCycle: 0x40,
} as const;

export type MockLlmStep =
  | { kind: 'token'; text: string; delay_ms: number }
  | { kind: 'error'; message: string; delay_ms: number }
  | { kind: 'done'; delay_ms: number }
  /** End the stream without Done/Err — simulates a server-side mid-stream close. */
  | { kind: 'truncate'; delay_ms: number }
  /** Hang the stream until cancel_solve is invoked. Test MUST cancel to unblock. */
  | { kind: 'timeout'; delay_ms: number };

export type MockAsrStep =
  | { kind: 'partial'; text: string; delay_ms: number }
  | { kind: 'final'; text: string; delay_ms: number }
  | { kind: 'error'; message: string; delay_ms: number }
  | { kind: 'closed'; delay_ms: number };

export interface CapturedLlmCall {
  messages_json: string;
  image_b64_present: boolean;
  code_language: string;
  max_tokens: number;
  temperature: number;
}

export interface HitTestSnapshot {
  rect_count: number;
  point_in_rect: boolean | null;
}

/** Mirrors src-tauri/src/e2e/event_log.rs::EventEntry. */
export interface EventEntry {
  name: string;
  /** JSON-encoded payload (Tauri delivers payloads as a JSON string). */
  payload_json: string;
  seq: number;
  epoch_ms: number;
}

/** Typed wrapper around the e2e_* IPC surface, evaluated inside the page. */
export class HarnessAPI {
  constructor(private page: Page) {}

  private invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    return this.page.evaluate(
      ([c, a]) => (window as any).__TAURI_INTERNALS__.invoke(c, a),
      [cmd, args ?? {}],
    ) as Promise<T>;
  }

  ping(): Promise<string> {
    return this.invoke('e2e_ping');
  }
  stateSnapshot(): Promise<StateSnapshot> {
    return this.invoke('e2e_get_state_snapshot');
  }
  windowSnapshot(): Promise<WindowSnapshot> {
    return this.invoke('e2e_get_window_snapshot');
  }
  setMockLlmProvider(steps: MockLlmStep[]): Promise<null> {
    return this.invoke('e2e_set_mock_llm_provider', { steps });
  }
  setMockAsrProvider(steps: MockAsrStep[]): Promise<null> {
    return this.invoke('e2e_set_mock_asr_provider', { steps });
  }
  capturedLlmCall(): Promise<CapturedLlmCall | null> {
    return this.invoke('e2e_get_captured_llm_call');
  }
  observedPcmCount(): Promise<number> {
    return this.invoke('e2e_get_observed_pcm_count');
  }
  resetRuntimeState(): Promise<null> {
    return this.invoke('e2e_reset_runtime_state');
  }
  injectPcm(samples: number[]): Promise<number> {
    return this.invoke('e2e_inject_pcm', { samples });
  }
  hitTestSnapshot(probeX?: number, probeY?: number): Promise<HitTestSnapshot> {
    return this.invoke('e2e_get_hit_test_snapshot', {
      probeX: probeX ?? null,
      probeY: probeY ?? null,
    });
  }
  /** Atomic set-rects-and-probe — defeats MouseEventTracker's 200 ms race. */
  probeHitTest(
    rects: number[][],
    probeX: number,
    probeY: number,
  ): Promise<HitTestSnapshot> {
    return this.invoke('e2e_probe_hit_test', { rects, probeX, probeY });
  }
  /** Snapshot the in-process event log for ordering assertions. */
  eventLog(): Promise<EventEntry[]> {
    return this.invoke('e2e_get_event_log');
  }
  clearEventLog(): Promise<null> {
    return this.invoke('e2e_clear_event_log');
  }
}

export interface LaunchOptions {
  binPath?: string;
  cdpPort?: number;
  /** ms to wait for CDP attach. Default 12 000. */
  cdpTimeout?: number;
  /** ms to wait for Vite. Default 20 000. */
  viteTimeout?: number;
  /** Use this config.toml content instead of the default deterministic one. */
  configToml?: string;
}

/**
 * Read the live config.toml the harness is managing. Restart-persistence
 * tests use this between launches: launch N writes via set_config IPC →
 * test snapshots the file → launch N+1 reboots with that exact content,
 * proving values survived a "restart" without altering disk state seen by
 * the user's normal dev workflow.
 */
export function readLiveConfigToml(): string {
  return readFileSync(CONFIG_PATH, 'utf-8');
}

export interface RuntimeHarness {
  page: Page;
  api: HarnessAPI;
  /** Stderr captured from the binary (for grep on `[cmd:capture] CALLED` etc). */
  stderr(): string;
  /** Tear down the binary, Vite, and the CDP browser. */
  shutdown(): Promise<void>;
}

// Debug builds resolve config from `<repo_root>/_local/config.toml` first
// (see src-tauri/src/config.rs::config_path). The harness must therefore
// manage THAT file — not %APPDATA%\anti_interview\config.toml — or any
// `set_config` IPC issued by tests writes through to the user's dev config
// without our backup/restore catching it. CONFIG_DIR is kept as a fallback
// for the (currently-not-exercised) production-build harness path.
const CONFIG_DIR =
  process.platform === 'win32'
    ? path.join(process.env.APPDATA ?? '', 'anti_interview')
    : path.join(process.env.HOME ?? '', '.config', 'anti_interview');
const DEV_CONFIG_PATH = path.join(REPO_ROOT, '_local', 'config.toml');
const PROD_CONFIG_PATH = path.join(CONFIG_DIR, 'config.toml');
// Pick whichever the binary will actually read in debug builds.
const CONFIG_PATH = DEV_CONFIG_PATH;
const CONFIG_BACKUP = path.join(REPO_ROOT, '_local', 'config.toml.harness.bak');

const DEFAULT_TOML = `[app]
language = "Auto"
programming_language = "Python"
max_history_rounds = 5

[overlay]
opacity = 0.95
position = "top-right"

[llm]
provider = "openai"
api_key = "harness-fake-key"
model = "gpt-5"

[asr]
provider = "volcano_ark"
access_key = "harness-fake-access"
app_key = "harness-fake-app"
language = "zh-CN"
`;

function ensureParent(filePath: string) {
  const parent = path.dirname(filePath);
  if (!existsSync(parent)) mkdirSync(parent, { recursive: true });
}

function backupConfig() {
  ensureParent(CONFIG_PATH);
  // If a stale backup is on disk from a previous crashed run, leave it alone
  // — restore() will overwrite it. Only refresh the backup if the live file
  // exists; if it doesn't, restoreConfig() will know to delete the live file.
  if (existsSync(CONFIG_PATH)) {
    copyFileSync(CONFIG_PATH, CONFIG_BACKUP);
  } else if (existsSync(CONFIG_BACKUP)) {
    // Indicate "no live file at backup time" by deleting the backup; the
    // restore step will remove the harness-written file too.
    unlinkSync(CONFIG_BACKUP);
  }
}
function restoreConfig() {
  if (existsSync(CONFIG_BACKUP)) {
    copyFileSync(CONFIG_BACKUP, CONFIG_PATH);
    unlinkSync(CONFIG_BACKUP);
  } else if (existsSync(CONFIG_PATH)) {
    // No backup means the file didn't exist at launch time — leaving the
    // harness-written file behind would be a leak.
    unlinkSync(CONFIG_PATH);
  }
}
function writeConfig(content: string) {
  ensureParent(CONFIG_PATH);
  writeFileSync(CONFIG_PATH, content, 'utf-8');
}

async function waitForUrl(url: string, timeoutMs: number): Promise<boolean> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(url, { method: 'GET' });
      if (r.ok || r.status < 500) return true;
    } catch {
      /* not ready yet */
    }
    await sleep(250);
  }
  return false;
}

function killTree(pid?: number) {
  if (!pid) return;
  if (process.platform === 'win32') {
    spawn('taskkill', ['/F', '/T', '/PID', String(pid)], {
      stdio: 'ignore',
      shell: true,
    });
  } else {
    try {
      process.kill(-pid, 'SIGKILL');
    } catch {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        /* already dead */
      }
    }
  }
}

export async function launchHarness(opts: LaunchOptions = {}): Promise<RuntimeHarness> {
  if (process.platform === 'darwin') {
    throw new Error(
      'launchHarness on macOS is not yet supported (WKWebView lacks CDP). ' +
        'Use the Rust-side runtime tests under cfg(target_os="macos") instead.',
    );
  }

  const binPath = opts.binPath ?? DEFAULT_BIN;
  const cdpPort = opts.cdpPort ?? DEFAULT_CDP_PORT;
  const cdpTimeout = opts.cdpTimeout ?? 12_000;
  const viteTimeout = opts.viteTimeout ?? 20_000;
  const tomlBody = opts.configToml ?? DEFAULT_TOML;

  if (!existsSync(binPath)) {
    throw new Error(
      `[harness] binary not found at ${binPath}. Build it first with:\n` +
        `  cd src-tauri && cargo build --features e2e-harness`,
    );
  }

  backupConfig();
  writeConfig(tomlBody);

  // Vite lifecycle: if :5174 is already serving (Playwright's webServer, a
  // dev's manual `npm run dev`, anything else), reuse it instead of trying
  // to bind the same port and silently letting Vite roll to :5175 — where
  // the binary's hardcoded devUrl wouldn't find it. Owning Vite ourselves
  // only when nothing else does keeps the harness path runnable both
  // standalone and under bare `playwright test` (which spins up mocked-web's
  // webServer too).
  let vite: ChildProcess | null = null;
  const viteAlreadyUp = await waitForUrl(`http://127.0.0.1:${VITE_PORT}/`, 800);
  if (!viteAlreadyUp) {
    vite = spawn('npm', ['run', 'dev'], {
      cwd: SRC_UI,
      stdio: ['ignore', 'pipe', 'pipe'],
      env: process.env,
      shell: true,
      detached: process.platform !== 'win32',
    });
    vite.stdout?.on('data', () => {});
    vite.stderr?.on('data', () => {});
    if (!(await waitForUrl(`http://127.0.0.1:${VITE_PORT}/`, viteTimeout))) {
      if (vite) killTree(vite.pid);
      restoreConfig();
      throw new Error(`[harness] Vite did not come up on :${VITE_PORT} within ${viteTimeout}ms`);
    }
  }

  // Spawn the binary with WebView2 CDP enabled.
  const child: ChildProcess = spawn(binPath, [], {
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort}`,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
    detached: process.platform !== 'win32',
  });

  let stderrBuf = '';
  child.stderr?.on('data', (b) => {
    stderrBuf += b.toString();
  });
  child.stdout?.on('data', () => {});

  // CDP attach with retry — the WebView takes a moment to bind.
  let browser: Browser | null = null;
  const cdpDeadline = Date.now() + cdpTimeout;
  while (!browser && Date.now() < cdpDeadline) {
    try {
      browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdpPort}`);
    } catch {
      await sleep(400);
    }
  }
  if (!browser) {
    killTree(child.pid);
    if (vite) killTree(vite.pid);
    restoreConfig();
    throw new Error(`[harness] CDP attach to :${cdpPort} timed out after ${cdpTimeout}ms`);
  }

  // Find the overlay page (Tauri loads at tauri.localhost or the Vite URL).
  let page: Page | null = null;
  const pageDeadline = Date.now() + 8_000;
  while (!page && Date.now() < pageDeadline) {
    for (const ctx of browser.contexts()) {
      for (const p of ctx.pages()) {
        const url = p.url();
        if (url.includes('tauri.localhost') || url.startsWith('http://127.0.0.1:5174')) {
          page = p;
          break;
        }
      }
      if (page) break;
    }
    if (!page) await sleep(200);
  }
  if (!page) {
    await browser.close().catch(() => {});
    killTree(child.pid);
    if (vite) killTree(vite.pid);
    restoreConfig();
    throw new Error('[harness] no overlay page found after CDP attach');
  }

  // Wait for React to mount the topbar so subsequent invokes hit a live app.
  try {
    await page.waitForSelector('.topbar', { timeout: 8_000 });
  } catch (e) {
    await browser.close().catch(() => {});
    killTree(child.pid);
    if (vite) killTree(vite.pid);
    restoreConfig();
    throw new Error(`[harness] React mount timed out: ${e}`);
  }

  const api = new HarnessAPI(page);

  return {
    page,
    api,
    stderr: () => stderrBuf,
    async shutdown() {
      try {
        await browser?.close();
      } catch {
        /* ignore */
      }
      killTree(child.pid);
      if (vite) killTree(vite.pid);
      // Brief pause so the OS releases the listening sockets before the next
      // test's harness instance tries to bind them.
      await sleep(800);
      restoreConfig();
    },
  };
}
