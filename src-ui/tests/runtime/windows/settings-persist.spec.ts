// T2 Desktop Runtime E2E — Phase 3 P1 #F3 / #F8
// (settings persistence + cross-cutting propagation).
//
// Production behavior under test:
//   - set_code_language: writes to InnerState AND save_config (persists).
//   - set_max_history_rounds: clamps to 10, writes state + persists.
//   - adjust_opacity: clamps + rounds + persists.
//   - set_hints: writes to InnerState only — NOT persisted (matches
//     commands.rs source; documented behavior).
//   - move_window: persists last_x/last_y to config.
//
// Cross-restart leg (proves disk persistence): captures the live config.toml
// after mutation, shuts the binary down, relaunches with the captured config,
// and re-reads via get_config IPC. A value survives only if save_config
// actually wrote it.

import { test, expect } from '@playwright/test';
import {
  launchHarness,
  readLiveConfigToml,
  type RuntimeHarness,
} from '../harness/binary';

test.describe('windows runtime: settings persistence + cross-cutting', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.afterEach(async () => {
    if (h) await h.shutdown();
  });

  test('set_code_language persists across simulated restart', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    await h.page.evaluate(() =>
      (window as any).electronAPI.setCodeLanguage('Rust'),
    );

    // In-process: the command writes both state and config.
    const stateAfter = await h.api.stateSnapshot();
    expect(stateAfter.code_language).toBe('Rust');

    const persisted = readLiveConfigToml();
    expect(persisted).toContain('programming_language = "Rust"');

    // Simulated restart: shut down, relaunch with the captured config.
    await h.shutdown();
    h = await launchHarness({ configToml: persisted });
    const cfg = await h.page.evaluate(
      () => (window as any).__TAURI_INTERNALS__.invoke('get_config') as Promise<any>,
    );
    expect(cfg.app.programming_language).toBe('Rust');
    const reload = await h.api.stateSnapshot();
    expect(reload.code_language).toBe('Rust');
  });

  test('set_max_history_rounds clamps at 10 and persists', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    // Above-clamp value must land at 10.
    await h.page.evaluate(() =>
      (window as any).electronAPI.setMaxHistoryRounds(99),
    );
    let state = await h.api.stateSnapshot();
    expect(state.max_history_rounds).toBe(10);
    expect(readLiveConfigToml()).toContain('max_history_rounds = 10');

    // In-range value lands as-is.
    await h.page.evaluate(() =>
      (window as any).electronAPI.setMaxHistoryRounds(3),
    );
    state = await h.api.stateSnapshot();
    expect(state.max_history_rounds).toBe(3);
    expect(readLiveConfigToml()).toContain('max_history_rounds = 3');
  });

  test('adjust_opacity clamps to [0.1, 1.0], rounds to 1 decimal, persists', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    // Default opacity from harness config = 0.95.
    let state = await h.api.stateSnapshot();
    expect(state.opacity).toBeCloseTo(0.95, 2);

    // 0.95 + 0.1 = 1.05 → clamped to 1.0, rounded.
    let next = await h.page.evaluate(
      () => (window as any).electronAPI.adjustOpacity(0.1) as Promise<number>,
    );
    expect(next).toBe(1.0);

    // 1.0 - 0.3 = 0.7 (floating-point safe at 1-decimal rounding).
    next = await h.page.evaluate(
      () => (window as any).electronAPI.adjustOpacity(-0.3) as Promise<number>,
    );
    expect(next).toBe(0.7);
    state = await h.api.stateSnapshot();
    expect(state.opacity).toBe(0.7);
    expect(readLiveConfigToml()).toContain('opacity = 0.7');

    // Decrement past floor → clamp at 0.1.
    next = await h.page.evaluate(
      () => (window as any).electronAPI.adjustOpacity(-5.0) as Promise<number>,
    );
    expect(next).toBe(0.1);
  });

  test('set_hints updates state without writing config', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    const before = readLiveConfigToml();
    await h.page.evaluate(() =>
      (window as any).electronAPI.setHints('deep_thinking: enabled'),
    );

    const state = await h.api.stateSnapshot();
    expect(state.hints).toBe('deep_thinking: enabled');

    // set_hints does not persist — config.toml byte-for-byte unchanged.
    const after = readLiveConfigToml();
    expect(after).toBe(before);
  });

  test('move_window persists last_x / last_y across simulated restart', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    const before = await h.api.windowSnapshot();

    await h.page.evaluate(() =>
      (window as any).electronAPI.moveWindow(40, 25),
    );
    // move_window is fire-and-forget but persists synchronously inside the
    // command. Poll briefly for the position move to settle.
    await expect
      .poll(async () => (await h.api.windowSnapshot()).outer_x, { timeout: 1_500 })
      .toBe(before.outer_x + 40);

    const expectedX = before.outer_x + 40;
    const expectedY = before.outer_y + 25;
    const persisted = readLiveConfigToml();
    expect(persisted).toContain(`last_x = ${expectedX}`);
    expect(persisted).toContain(`last_y = ${expectedY}`);

    // Simulated restart: relaunch with the persisted config.
    await h.shutdown();
    h = await launchHarness({ configToml: persisted });
    const after = await h.api.windowSnapshot();
    expect(after.outer_x).toBe(expectedX);
    expect(after.outer_y).toBe(expectedY);
  });

  test('REGRESSION: max_history_rounds reloads into the SettingsPanel UI after restart', async () => {
    // This is the gap my earlier settings-persist test missed: it only proved
    // the backend round-trip + raw config TOML, not that the frontend useEffect
    // in App.tsx puts the saved value into React state. App.tsx reads from
    // cfg.audio.max_history_rounds, but config.rs puts the field under
    // cfg.app — so the React state silently falls back to its useState
    // default of 5 after a restart with a persisted value. If the user then
    // touches +/- in Settings, the wrong (default) value gets persisted,
    // stomping their saved preference.

    h = await launchHarness();
    await h.api.resetRuntimeState();

    await h.page.evaluate(() =>
      (window as any).electronAPI.setMaxHistoryRounds(3),
    );

    // Sanity: backend + raw config are correct (this is what the earlier
    // test relied on — and what's lying to us).
    const cfg = await h.page.evaluate(
      () => (window as any).__TAURI_INTERNALS__.invoke('get_config') as Promise<any>,
    );
    expect(cfg.app.max_history_rounds).toBe(3);
    expect((await h.api.stateSnapshot()).max_history_rounds).toBe(3);

    const persisted = readLiveConfigToml();
    expect(persisted).toContain('max_history_rounds = 3');

    // Simulated restart: relaunch with the captured config — the persisted
    // value must propagate into the React state via App.tsx's useEffect.
    await h.shutdown();
    h = await launchHarness({ configToml: persisted });

    // Open the SettingsPanel by clicking the topbar gear so React mounts it
    // with the maxHistoryRounds prop pulled from App state.
    // SettingsPanel renders `<span class="settings-rounds-value">{n}</span>`.
    await h.page.locator('.topbar-btn').last().click();
    await h.page.waitForSelector('.settings-rounds-value', { timeout: 3_000 });
    const displayed = await h.page.locator('.settings-rounds-value').textContent();
    expect(displayed?.trim(), 'SettingsPanel must show persisted value, not React default').toBe('3');
  });

  test('cross-cutting propagation: hints + code_language reach mock LLM payload', async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    // Configure cross-cutting state.
    await h.page.evaluate(() =>
      (window as any).electronAPI.setHints('deep_thinking: enabled'),
    );
    await h.page.evaluate(() =>
      (window as any).electronAPI.setCodeLanguage('TypeScript'),
    );

    // Capture + mock LLM + solve.
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'ack', delay_ms: 5 },
      { kind: 'done', delay_ms: 5 },
    ]);
    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);
    await h.page.evaluate(() => (window as any).electronAPI.solve());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solve_counter, {
        timeout: 4_000,
      })
      .toBe(1);

    const captured = await h.api.capturedLlmCall();
    expect(captured).not.toBeNull();
    expect(captured!.code_language).toBe('TypeScript');
    expect(captured!.messages_json).toContain('deep_thinking: enabled');
    expect(captured!.messages_json).toContain('TypeScript');
  });
});
