/**
 * Register global shortcuts from the frontend using Tauri's JS API.
 * Handles React StrictMode double-mount by unregistering first.
 *
 * Windows: Ctrl+Letter (core), Alt+Arrow (scroll), Ctrl+Arrow (move).
 * macOS:   Option+Letter (core), Cmd+Arrow (scroll), Option+Arrow (move).
 */

import { register, unregisterAll } from '@tauri-apps/plugin-global-shortcut';
import { platform } from '@tauri-apps/plugin-os';

interface ShortcutHandlers {
  onCapture: () => void;
  onSolve: () => void;
  onToggle: () => void;
  onClear: () => void;
  onAudioToggle: () => void;
  onQuit: () => void;
  onToggleTheme: () => void;
  onMoveWindow: (dx: number, dy: number) => void;
  onScroll: (dir: 'up' | 'down') => void;
  onDeleteLastSegment: () => void;
  onOpacityDown: () => void;
  onOpacityUp: () => void;
  onZoomOut: () => void;
  onZoomIn: () => void;
  onToggleDeepThinking: () => void;
  onSaveScreenshot: () => void;
}

/** Result of a registration pass — used by the UI to surface diagnostics. */
export interface ShortcutRegistrationReport {
  total: number;
  registered: string[];
  failed: { shortcut: string; error: string }[];
  platformDetected: string;
}

export async function registerGlobalShortcuts(
  handlers: ShortcutHandlers,
): Promise<ShortcutRegistrationReport> {
  const report: ShortcutRegistrationReport = {
    total: 0,
    registered: [],
    failed: [],
    platformDetected: '<unknown>',
  };

  // Unregister all first — handles React StrictMode double-mount and stale state.
  console.log('[shortcuts] starting registration pass');
  try {
    await unregisterAll();
    console.log('[shortcuts] unregisterAll OK');
  } catch (e) {
    console.warn('[shortcuts] unregisterAll failed (may be first run):', e);
  }

  // Detect platform — synchronous, but can throw if plugin internals missing.
  let isMac = false;
  try {
    const p = platform();
    report.platformDetected = String(p);
    isMac = p === 'macos';
    console.log(`[shortcuts] platform = ${p}, isMac = ${isMac}`);
  } catch (e) {
    console.error('[shortcuts] platform() threw — defaulting to non-mac:', e);
    report.platformDetected = `error: ${(e as Error)?.message || e}`;
  }

  // Modifier strategy:
  //  - Control+Letter on Windows / Option (Alt) +Letter on macOS
  //  - Alt+Arrow on Windows / Super (Cmd) +Arrow on macOS  for scroll
  //  - Same as core for window movement
  const coreMod = isMac ? 'Alt' : 'Control';
  const scrollMod = isMac ? 'Super' : 'Alt';
  const moveMod = coreMod;

  // Build the full registration plan upfront so logs/tests can see it.
  type Spec = { combo: string; fire: () => void; label: string };
  const plan: Spec[] = [
    { combo: `${coreMod}+H`, fire: handlers.onCapture, label: 'capture' },
    { combo: `${coreMod}+Enter`, fire: handlers.onSolve, label: 'solve' },
    { combo: `${coreMod}+M`, fire: handlers.onToggle, label: 'toggle' },
    { combo: `${coreMod}+R`, fire: handlers.onClear, label: 'clear' },
    { combo: `${coreMod}+A`, fire: handlers.onAudioToggle, label: 'audio_toggle' },
    { combo: `${coreMod}+Q`, fire: handlers.onQuit, label: 'quit' },
    { combo: `${coreMod}+5`, fire: handlers.onToggleTheme, label: 'theme' },
    { combo: `${coreMod}+D`, fire: handlers.onDeleteLastSegment, label: 'delete_last_seg' },
    { combo: `${coreMod}+[`, fire: handlers.onOpacityDown, label: 'opacity_down' },
    { combo: `${coreMod}+]`, fire: handlers.onOpacityUp, label: 'opacity_up' },
    { combo: `${coreMod}+8`, fire: handlers.onZoomOut, label: 'zoom_out' },
    { combo: `${coreMod}+9`, fire: handlers.onZoomIn, label: 'zoom_in' },
    { combo: `${coreMod}+T`, fire: handlers.onToggleDeepThinking, label: 'deep_thinking' },
    { combo: `${coreMod}+Shift+P`, fire: handlers.onSaveScreenshot, label: 'save_screenshot' },
    { combo: `${scrollMod}+Up`, fire: () => handlers.onScroll('up'), label: 'scroll_up' },
    { combo: `${scrollMod}+Down`, fire: () => handlers.onScroll('down'), label: 'scroll_down' },
    { combo: `${moveMod}+Up`, fire: () => handlers.onMoveWindow(0, -30), label: 'move_up' },
    { combo: `${moveMod}+Down`, fire: () => handlers.onMoveWindow(0, 30), label: 'move_down' },
    { combo: `${moveMod}+Left`, fire: () => handlers.onMoveWindow(-30, 0), label: 'move_left' },
    { combo: `${moveMod}+Right`, fire: () => handlers.onMoveWindow(30, 0), label: 'move_right' },
  ];
  report.total = plan.length;

  for (const spec of plan) {
    try {
      await register(spec.combo, (event) => {
        // Log every event the OS delivers so the user can verify in DevTools
        // that registration is actually wired through to the handler.
        console.log(`[shortcuts] event: ${spec.combo} state=${event.state} (${spec.label})`);
        if (event.state === 'Pressed') {
          spec.fire();
        }
      });
      report.registered.push(spec.combo);
      console.log(`[shortcuts] registered ${spec.combo} (${spec.label})`);
    } catch (e) {
      const msg = (e as Error)?.message || String(e);
      report.failed.push({ shortcut: spec.combo, error: msg });
      console.error(`[shortcuts] FAILED ${spec.combo} (${spec.label}):`, msg);
    }
  }

  console.log(
    `[shortcuts] registration complete: ${report.registered.length}/${report.total} OK, ` +
      `${report.failed.length} failed`,
  );
  if (report.failed.length > 0) {
    console.error(
      '[shortcuts] failures:',
      report.failed.map((f) => `${f.shortcut}: ${f.error}`).join(' | '),
    );
  }

  return report;
}
