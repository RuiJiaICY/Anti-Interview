/**
 * Real integration tests — load the actual React app via Vite dev server,
 * mock the Tauri IPC layer (including Channel-based plugin handlers), and
 * verify boot, shortcut registration, key-press routing, layout centering,
 * and IPC fan-out.
 *
 * This suite catches bugs that pure CSS-overflow tests cannot: dead command
 * names, broken `register()` flows, mis-routed key events, and TopBar
 * layout regressions.
 */

import { test, expect, type Page } from '@playwright/test';

/**
 * Inject a Tauri IPC mock BEFORE any app code runs.
 *
 * Records every invoke() in `window.__INVOKE_CALLS__`.
 *
 * For `plugin:global-shortcut|register`, we extract the Channel handler's
 * `.onmessage` callback and stash it in `window.__SHORTCUT_HANDLERS__`
 * keyed by combo string, so tests can simulate the OS dispatching a
 * key press without needing a real Tauri runtime.
 */
async function mockTauri(page: Page) {
  await page.addInitScript(() => {
    const invokeCalls: Array<{ cmd: string; args: any }> = [];
    const shortcutHandlers: Record<string, (e: any) => void> = {};
    // event-name -> list of callback IDs (one per listen() registration).
    // Tests dispatch via window[`_${id}`] which transformCallback installs.
    const eventListeners: Record<string, number[]> = {};
    (window as any).__INVOKE_CALLS__ = invokeCalls;
    (window as any).__SHORTCUT_HANDLERS__ = shortcutHandlers;
    (window as any).__EVENT_LISTENERS__ = eventListeners;

    // Sanitize args for serialization (drop Channel + functions, keep scalars).
    const sanitize = (args: any) => {
      try {
        return JSON.parse(JSON.stringify(args, (_k, v) => {
          if (typeof v === 'function') return '<fn>';
          if (v && typeof v === 'object' && 'onmessage' in v && '__id__' in v) return '<Channel>';
          if (v && typeof v === 'object' && typeof v.onmessage === 'function') return '<Channel>';
          return v;
        }));
      } catch {
        return '<unserializable>';
      }
    };

    let callbackIdCounter = 1;

    // os plugin reads from this synchronous internals object — populated by
    // the real Tauri runtime at app startup. Mock it so platform() works.
    (window as any).__TAURI_OS_PLUGIN_INTERNALS__ = {
      platform: 'windows',
      eol: '\r\n',
      version: '10.0.26200',
      family: 'windows',
      arch: 'x86_64',
      hostname: 'test-host',
      locale: 'en-US',
      type: 'Windows_NT',
    };

    (window as any).__TAURI_INTERNALS__ = {
      transformCallback: (cb: (...args: any[]) => any, _once = false) => {
        const id = callbackIdCounter++;
        (window as any)[`_${id}`] = (data: any) => cb(data);
        return id;
      },
      unregisterCallback: (_id: number) => { /* noop */ },
      invoke: async (cmd: string, args: any = {}) => {
        invokeCalls.push({ cmd, args: sanitize(args) });

        // Capture shortcut handlers from register calls so tests can trigger
        // the registered onmessage callback directly (simulating OS key press).
        if (cmd === 'plugin:global-shortcut|register') {
          const shortcuts: string[] = Array.isArray(args?.shortcuts) ? args.shortcuts : [];
          const channel = args?.handler;
          const onmsg = channel?.onmessage;
          if (typeof onmsg === 'function') {
            for (const s of shortcuts) shortcutHandlers[s] = onmsg;
          }
          return null;
        }

        // Stub responses for other plugin & app commands
        if (cmd === 'plugin:os|platform') return 'windows';
        if (cmd === 'plugin:global-shortcut|unregister') return null;
        if (cmd === 'plugin:global-shortcut|unregister_all') return null;
        if (cmd === 'plugin:event|listen') {
          const evName: string = args?.event;
          const handlerId: number = args?.handler;
          if (typeof evName === 'string' && typeof handlerId === 'number') {
            (eventListeners[evName] ||= []).push(handlerId);
          }
          return Math.floor(Math.random() * 1_000_000) + 1;
        }
        if (cmd === 'plugin:event|unlisten') return null;
        if (cmd === 'get_config') {
          return {
            app: { language: 'Auto', programming_language: 'Python', max_history_rounds: 5 },
            overlay: { opacity: 0.95, position: 'top-right' },
            llm: { provider: 'openai', api_key: '', model: 'gpt-5', base_url: '', api_version: '', extra_headers: [] },
            asr: { provider: 'volcano_ark', access_token: '', app_id: '', language: 'zh-CN', ws_url: '' },
          };
        }
        if (cmd === 'set_stage') return null;
        if (cmd === 'sync_interactive_rects') return null;
        if (cmd === 'capture') return null;
        if (cmd === 'solve') return null;
        if (cmd === 'audio_toggle') return { active: false };
        return null;
      },
    };
  });
}

/** Wait until shortcut registration has finished (or timeout). */
async function waitForShortcutsRegistered(page: Page, expected: number, timeoutMs = 4000) {
  await page.waitForFunction(
    (n) => Object.keys((window as any).__SHORTCUT_HANDLERS__ || {}).length >= n,
    expected,
    { timeout: timeoutMs },
  );
}

const ALL_SHORTCUTS = [
  'Control+H',     'Control+Enter', 'Control+M',     'Control+R',
  'Control+A',     'Control+Q',     'Control+5',     'Control+D',
  'Control+[',     'Control+]',     'Control+8',     'Control+9',
  'Control+T',
  'Alt+Up',        'Alt+Down',
  'Control+Up',    'Control+Down',  'Control+Left',  'Control+Right',
];

test.describe('App integration — boot', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  test('app boots without page errors and renders TopBar', async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (err) => errors.push(err.message));
    page.on('console', (msg) => {
      if (msg.type() === 'error') errors.push(`console.error: ${msg.text()}`);
    });

    await page.goto('/');
    await expect(page.locator('.topbar')).toBeVisible({ timeout: 10_000 });
    await expect(page.locator('.topbar-logo .name')).toHaveText('AntiInterview');
    expect(errors, `unexpected errors: ${errors.join(' | ')}`).toEqual([]);
  });

  test('TopBar shows all four action buttons', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    const buttons = page.locator('.topbar-actions .topbar-btn');
    await expect(buttons).toHaveCount(4);
    await expect(buttons.nth(0)).toContainText('截图');
    await expect(buttons.nth(1)).toContainText('音频');
    await expect(buttons.nth(2)).toContainText('解题');
    await expect(buttons.nth(3)).toContainText('显示/隐藏');
  });

  test('settings (gear) button is visible in right-actions', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await expect(page.locator('.topbar-right-actions .topbar-btn')).toHaveCount(1);
  });
});

test.describe('App integration — TopBar layout (centering)', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  test('action buttons are visually centered horizontally', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 48 });
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.waitForTimeout(200);

    const topbar = await page.locator('.topbar').boundingBox();
    const actions = await page.locator('.topbar-actions').boundingBox();

    expect(topbar).not.toBeNull();
    expect(actions).not.toBeNull();

    const topbarCenter = topbar!.x + topbar!.width / 2;
    const actionsCenter = actions!.x + actions!.width / 2;
    const offset = Math.abs(topbarCenter - actionsCenter);

    expect(
      offset,
      `actions not centered: topbar.center=${topbarCenter.toFixed(1)} ` +
      `actions.center=${actionsCenter.toFixed(1)} offset=${offset.toFixed(1)}px`,
    ).toBeLessThanOrEqual(8); // within 8px to account for sub-pixel rounding
  });

  test('left group ends before action buttons start', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 48 });
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });

    const left = await page.locator('.topbar-side-left').boundingBox();
    const actions = await page.locator('.topbar-actions').boundingBox();
    expect(left!.x + left!.width).toBeLessThanOrEqual(actions!.x + 1);
  });

  test('right group starts after action buttons end', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 48 });
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });

    const actions = await page.locator('.topbar-actions').boundingBox();
    const right = await page.locator('.topbar-side-right').boundingBox();
    expect(actions!.x + actions!.width).toBeLessThanOrEqual(right!.x + 1);
  });

  test('settings gear stays inside the 780px window', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 48 });
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });

    const gear = await page.locator('.topbar-right-actions .topbar-btn').boundingBox();
    expect(gear!.x + gear!.width).toBeLessThanOrEqual(780);
  });
});

test.describe('App integration — global shortcuts registration', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  test('all 19 shortcuts are registered', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const handlers = await page.evaluate(
      () => Object.keys((window as any).__SHORTCUT_HANDLERS__),
    );
    const missing = ALL_SHORTCUTS.filter((s) => !handlers.includes(s));
    expect(
      missing,
      `missing handlers: ${missing.join(', ')}\nregistered: ${handlers.sort().join(', ')}`,
    ).toEqual([]);
  });

  test('unregisterAll fires before any register', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, 1);

    const calls: Array<{ cmd: string }> = await page.evaluate(
      () => (window as any).__INVOKE_CALLS__,
    );
    const firstUnregisterAllIdx = calls.findIndex(
      (c) => c.cmd === 'plugin:global-shortcut|unregister_all',
    );
    const firstRegisterIdx = calls.findIndex(
      (c) => c.cmd === 'plugin:global-shortcut|register',
    );
    expect(firstUnregisterAllIdx).toBeGreaterThanOrEqual(0);
    expect(firstRegisterIdx).toBeGreaterThanOrEqual(0);
    expect(firstUnregisterAllIdx).toBeLessThan(firstRegisterIdx);
  });
});

test.describe('App integration — shortcut handlers actually fire', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  /**
   * Simulate the OS dispatching a key press by directly calling the
   * registered Channel.onmessage handler. This is exactly what the real
   * Tauri runtime does when global-shortcut delivers a keypress.
   */
  async function pressShortcut(page: Page, combo: string) {
    await page.evaluate((c) => {
      const handler = (window as any).__SHORTCUT_HANDLERS__[c];
      if (!handler) throw new Error(`no handler for ${c}`);
      handler({ state: 'Pressed', shortcut: c, id: Math.floor(Math.random() * 1e9) });
    }, combo);
    await page.waitForTimeout(80);
  }

  test('Control+H press → invoke "capture"', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    // Snapshot calls so we only check post-press behaviour
    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+H');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'capture')).toBe(true);
  });

  test('Control+Enter press → invoke "solve"', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+Enter');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'solve')).toBe(true);
  });

  test('Control+A press → invoke "audio_toggle"', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+A');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'audio_toggle')).toBe(true);
  });

  test('Control+M press → invoke "toggle_visibility"', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+M');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'toggle_visibility')).toBe(true);
  });

  test('Control+Q press → invoke "quit_app"', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+Q');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'quit_app')).toBe(true);
  });

  test('Control+Up press → invoke "move_window" with dx=0,dy=-30', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await pressShortcut(page, 'Control+Up');
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const moveCall = after.slice(before.length).find((c) => c.cmd === 'move_window');
    expect(moveCall).toBeDefined();
    expect(moveCall.args).toMatchObject({ dx: 0, dy: -30 });
  });

  test('Released event does NOT fire handler (only Pressed does)', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForShortcutsRegistered(page, ALL_SHORTCUTS.length);

    const before: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await page.evaluate(() => {
      const h = (window as any).__SHORTCUT_HANDLERS__['Control+H'];
      h({ state: 'Released', shortcut: 'Control+H', id: 1 });
    });
    await page.waitForTimeout(80);
    const after: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    const newCalls = after.slice(before.length);
    expect(newCalls.some((c) => c.cmd === 'capture')).toBe(false);
  });
});

test.describe('App integration — UI button clicks', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  test('clicking the screenshot button invokes capture command', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.locator('.topbar-actions .topbar-btn').first().click();
    await page.waitForTimeout(150);
    const calls = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    expect(calls.some((c: any) => c.cmd === 'capture')).toBe(true);
  });

  test('clicking the solve button invokes solve command', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.locator('.topbar-actions .topbar-btn.resolve-cta').click();
    await page.waitForTimeout(150);
    const calls = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    expect(calls.some((c: any) => c.cmd === 'solve')).toBe(true);
  });

  test('opening settings panel reveals shortcut list and language selector', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.locator('.topbar-right-actions .topbar-btn').click();
    await expect(page.locator('.settings-panel')).toBeVisible({ timeout: 2000 });
    await expect(page.locator('.settings-panel')).toContainText('快捷键');
    await expect(page.locator('.settings-panel')).toContainText('编程语言');
    await expect(page.locator('.settings-panel')).toContainText('音频设置');
  });

  test('audio toggle button click invokes audio_toggle command', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.locator('.topbar-actions .topbar-btn').nth(1).click();
    await page.waitForTimeout(200);
    const calls = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    expect(calls.some((c: any) => c.cmd === 'audio_toggle')).toBe(true);
  });
});

test.describe('App integration — initial config load', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  test('get_config is called on mount', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await page.waitForTimeout(300);
    const calls = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    expect(calls.some((c: any) => c.cmd === 'get_config')).toBe(true);
  });
});

test.describe('App integration — error code → toast routing', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  /** Wait until at least one `error` listener has been registered. */
  async function waitForErrorListener(page: Page) {
    await page.waitForFunction(
      () => ((window as any).__EVENT_LISTENERS__?.error || []).length > 0,
      undefined,
      { timeout: 5_000 },
    );
  }

  /** Dispatch an `error` event payload to every registered listener. */
  async function fireErrorEvent(page: Page, payload: { code: string; message: string }) {
    await page.evaluate((p) => {
      const ids: number[] = (window as any).__EVENT_LISTENERS__?.error || [];
      for (const id of ids) {
        const fn = (window as any)[`_${id}`];
        if (typeof fn === 'function') {
          // Tauri delivers a full Event<T> wrapper, not the bare payload.
          fn({ event: 'error', id, payload: p });
        }
      }
    }, payload);
  }

  test('no_api_key code shows the LLM API Key toast', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForErrorListener(page);

    await fireErrorEvent(page, { code: 'no_api_key', message: '请在设置中配置 LLM API Key' });

    const toast = page.locator('.topbar-toast.error');
    await expect(toast).toBeVisible({ timeout: 2_000 });
    await expect(toast).toContainText('请在设置中配置 LLM API Key');
  });

  test('no_asr_key code shows the ASR Access Token toast', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForErrorListener(page);

    await fireErrorEvent(page, { code: 'no_asr_key', message: '请在设置中配置 ASR Access Token' });

    const toast = page.locator('.topbar-toast.error');
    await expect(toast).toBeVisible({ timeout: 2_000 });
    await expect(toast).toContainText('请在设置中配置 ASR Access Token');
  });

  test('CREDITS_EXHAUSTED code shows the credits-exhausted toast (regression)', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForErrorListener(page);

    await fireErrorEvent(page, { code: 'CREDITS_EXHAUSTED', message: 'CREDITS_EXHAUSTED' });

    const toast = page.locator('.topbar-toast.error');
    await expect(toast).toBeVisible({ timeout: 2_000 });
    await expect(toast).toContainText('额度已用完，请续费');
  });
});

test.describe('App integration — capture does NOT cascade to thinking', () => {
  test.beforeEach(async ({ page }) => { await mockTauri(page); });

  async function waitForStageListener(page: Page) {
    await page.waitForFunction(
      () => ((window as any).__EVENT_LISTENERS__?.['stage-changed'] || []).length > 0,
      undefined,
      { timeout: 5_000 },
    );
  }

  async function fireStageEvent(page: Page, stage: string) {
    await page.evaluate((s) => {
      const ids: number[] = (window as any).__EVENT_LISTENERS__?.['stage-changed'] || [];
      for (const id of ids) {
        const fn = (window as any)[`_${id}`];
        if (typeof fn === 'function') {
          fn({ event: 'stage-changed', id, payload: s });
        }
      }
    }, stage);
  }

  /**
   * Simulates the real InstantAnswer-style backend: capture emits
   * stage-changed:captured, and the frontend separately invokes set_stage
   * to resize the window. set_stage MUST NOT echo stage-changed back —
   * if it did, React would cascade captured -> thinking even though no
   * solve is in flight, and the UI would be stuck "thinking" forever.
   * The mock at the top of this file already returns null for set_stage
   * without firing the stage-changed listener, matching the post-fix
   * Rust contract.
   */
  test('after stage-changed:captured, status reads "Captured" and stays there', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForStageListener(page);

    await fireStageEvent(page, 'captured');

    // Status flips to "Captured" (Chinese: 已截图). Must NOT show "思考中..." (Thinking...).
    const stateLine = page.locator('.topbar-state');
    await expect(stateLine).toBeVisible({ timeout: 2_000 });
    await expect(stateLine).toHaveText('已截图');
    await expect(stateLine).not.toHaveClass(/thinking/);

    // Hold for ~700ms to give any rogue cascade time to fire, then re-assert.
    await page.waitForTimeout(700);
    const text = await stateLine.textContent();
    expect(text?.trim()).toBe('已截图');
  });

  test('frontend invokes set_stage to resize after capture, but does NOT cascade React state', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForStageListener(page);

    const callsBefore: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);
    await fireStageEvent(page, 'captured');
    await page.waitForTimeout(200);
    const callsAfter: any[] = await page.evaluate(() => (window as any).__INVOKE_CALLS__);

    const newCalls = callsAfter.slice(callsBefore.length);
    const setStageCalls = newCalls.filter((c) => c.cmd === 'set_stage');

    expect(
      setStageCalls.length,
      'frontend must invoke set_stage at least once after capture (to resize window)',
    ).toBeGreaterThanOrEqual(1);
    expect(setStageCalls.some((c) => c.args?.stage === 'thinking')).toBe(true);

    // The status must still read 已截图 (Captured), not 思考中 (Thinking).
    // If set_stage echoed stage-changed:thinking back, status would have flipped.
    await expect(page.locator('.topbar-state')).toHaveText('已截图');
  });

  test('legit stage-changed:thinking still flips status to "Thinking..."', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForStageListener(page);

    await fireStageEvent(page, 'captured');
    await page.waitForTimeout(100);
    await fireStageEvent(page, 'thinking');

    const stateLine = page.locator('.topbar-state');
    await expect(stateLine).toHaveText('思考中...', { timeout: 2_000 });
    await expect(stateLine).toHaveClass(/thinking/);
  });

  test('after stream finishes, stage-changed:complete unsticks the UI from thinking', async ({ page }) => {
    await page.goto('/');
    await page.waitForSelector('.topbar', { timeout: 10_000 });
    await waitForStageListener(page);

    // Walk through the real solve sequence: capture -> thinking -> complete.
    await fireStageEvent(page, 'captured');
    await page.waitForTimeout(50);
    await fireStageEvent(page, 'thinking');
    const stateLine = page.locator('.topbar-state');
    await expect(stateLine).toHaveText('思考中...', { timeout: 2_000 });

    await fireStageEvent(page, 'complete');
    // Status should flip to Done (Chinese: 完成). If the backend forgot to
    // emit complete after run_solve_stream finishes, the UI would stay
    // "思考中..." forever — exactly the user-reported "stuck in thinking".
    await expect(stateLine).toHaveText('完成', { timeout: 2_000 });
    await expect(stateLine).not.toHaveClass(/thinking/);
  });
});
