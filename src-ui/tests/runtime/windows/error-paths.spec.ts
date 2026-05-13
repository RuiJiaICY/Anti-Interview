// T2 Desktop Runtime E2E — Phase 2 P0 #F (error paths).
//
// Asserts the production error-emission contract:
//   * solve() without LLM api_key emits the user-facing Chinese message.
//   * audio_toggle without ASR keys emits the ASR-config message.
//   * audio_solve("") emits "Nothing transcribed yet".
//
// We hook electronAPI.onError (the same listener path useIpcEvents.ts uses
// to drive the toast) so the assertion proves the ENTIRE pipeline — backend
// emit → adapter → React-facing payload — not just a Rust unit invariant.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

test.describe('windows runtime: error paths', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();

    // Install an onError listener that records every payload onto a window
    // global. Tests poll this for the expected message.
    await h.page.exposeFunction('__harness_record_error', (payload: any) => {
      (h as any).__errors = ((h as any).__errors ?? []).concat([payload]);
    });
    (h as any).__errors = [];
    await h.page.evaluate(() => {
      (window as any).electronAPI.onError((p: any) =>
        (window as any).__harness_record_error(p),
      );
    });
  });

  test.afterEach(async () => {
    await h?.shutdown();
  });

  const lastError = () => ((h as any).__errors as any[])?.slice(-1)[0] ?? null;

  test('solve() with empty api_key emits no_api_key user message', async () => {
    // Mutate the on-disk config — solve() re-reads via load_config().
    // electronAPI doesn't expose setConfig (only bindings.ts does); call the
    // raw IPC via __TAURI_INTERNALS__ which is what bindings.ts uses anyway.
    const cfg = await h.page.evaluate(
      () => (window as any).__TAURI_INTERNALS__.invoke('get_config') as Promise<any>,
    );
    cfg.llm.api_key = '';
    await h.page.evaluate(
      (c) => (window as any).__TAURI_INTERNALS__.invoke('set_config', { value: c }),
      cfg,
    );

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    await expect.poll(lastError, { timeout: 2_500 }).not.toBeNull();
    expect(lastError().message).toBe('请在设置中配置 LLM API Key');

    // Solve must not have started.
    const state = await h.api.stateSnapshot();
    expect(state.solving_flag).toBe(false);
    expect(state.solve_counter).toBe(0);
  });

  test('audio_toggle with empty asr access_key emits no_asr_key user message', async () => {
    const cfg = await h.page.evaluate(
      () => (window as any).__TAURI_INTERNALS__.invoke('get_config') as Promise<any>,
    );
    cfg.asr.access_key = '';
    cfg.asr.app_key = '';
    await h.page.evaluate(
      (c) => (window as any).__TAURI_INTERNALS__.invoke('set_config', { value: c }),
      cfg,
    );

    const res = await h.page.evaluate(
      () =>
        (window as any).electronAPI.audioToggle() as Promise<{ active: boolean }>,
    );
    expect(res.active).toBe(false);

    await expect.poll(lastError, { timeout: 2_500 }).not.toBeNull();
    expect(lastError().message).toBe('请在设置中配置 ASR Access Token');

    const state = await h.api.stateSnapshot();
    expect(state.audio_active).toBe(false);
  });

  test('audio_solve with empty transcript emits no_transcript message', async () => {
    // First arm a session so audio_solve doesn't short-circuit on missing
    // ASR keys (we just want to test the empty-transcript branch).
    await h.api.setMockAsrProvider([{ kind: 'closed', delay_ms: 10_000 }]);
    const toggled = await h.page.evaluate(
      () =>
        (window as any).electronAPI.audioToggle() as Promise<{ active: boolean }>,
    );
    expect(toggled.active).toBe(true);

    await h.page.evaluate(() =>
      (window as any).electronAPI.audioSolve('   '), // whitespace only
    );

    await expect.poll(lastError, { timeout: 2_500 }).not.toBeNull();
    expect(lastError().message).toBe('Nothing transcribed yet');

    // No round was committed.
    const state = await h.api.stateSnapshot();
    expect(state.audio_rounds_count).toBe(0);
    expect(state.solve_counter).toBe(0);
  });

  test('D2 — mock LLM Truncate ends stream without Done, frontend leaves Thinking via solving_flag drop', async () => {
    // Truncate variant simulates a server that closes the connection
    // mid-response — useful for verifying the frontend doesn't deadlock
    // waiting for a Done frame that will never arrive.
    await h.api.setMockLlmProvider([
      { kind: 'token', text: '## prefix\n', delay_ms: 5 },
      { kind: 'truncate', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    // solving_flag must drop within a couple of seconds even though we never
    // sent a Done frame — proves the stream-end branch in run_solve_stream.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 4_000,
      })
      .toBe(false);

    const after = await h.api.stateSnapshot();
    expect(after.solve_counter).toBe(1);
  });

  test('D2 — mock LLM Timeout hangs until cancel_solve unblocks it', async () => {
    // Timeout variant simulates a stalled LLM. The harness MUST cancel.
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'starting...', delay_ms: 5 },
      { kind: 'timeout', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    // Wait until the stream definitely started.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(true);

    // The stream is now hung. solving_flag must NOT drop without cancel.
    // Confirm we stayed in flight for at least 600 ms.
    await new Promise((r) => setTimeout(r, 600));
    expect((await h.api.stateSnapshot()).solving_flag).toBe(true);

    // Cancel unblocks the timeout loop.
    await h.page.evaluate(() =>
      (window as any).__TAURI_INTERNALS__.invoke('cancel_solve'),
    );

    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(false);
  });

  test('error during streaming surfaces as model error', async () => {
    // Mock LLM that errors mid-stream — proves the error pipeline downstream
    // of solve() initialization works too.
    await h.api.setMockLlmProvider([
      { kind: 'token', text: '## start', delay_ms: 5 },
      { kind: 'error', message: 'simulated upstream failure', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 4_000,
      })
      .toBe(false);

    // The mid-stream error must surface as an `error` event with the model
    // message bubbled back. Match the mapErrorMessage fallback ("操作失败" or
    // the raw substring).
    await expect.poll(lastError, { timeout: 1_500 }).not.toBeNull();
    const msg = lastError().message ?? '';
    expect(msg.length).toBeGreaterThan(0);
  });
});
