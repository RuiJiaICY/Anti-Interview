// T2 Desktop Runtime E2E — Windows P0 #2 / #3 / #5 (per
// E2E_IMPLEMENTATION_PLAN.md §10).
//
// Drives the real anti-interview.exe (built --features e2e-harness) through
// the canonical capture-then-solve flow with a scripted mock LLM.
//
// IMPORTANT — frontend optimistic stage transition:
// On `screenshot-captured`, useIpcEvents.ts calls `api.setStage('thinking')`
// to pre-resize the overlay before the LLM stream arrives. Backend's
// set_stage writes `state.stage` as a side effect, so polling state.stage
// for 'captured' is NEVER going to win the race. The reliable signals that
// capture() actually ran are:
//   - state.last_screenshot_size > 0 (the screenshot bytes were stored)
//   - state.solve_counter == 0 (solve has not yet consumed them)
//   - stderr contains "[cmd:capture] CALLED"
// Only after explicit `electronAPI.solve()` does solve_counter increment and
// last_screenshot get drained. Tests below assert on those signals.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

test.describe('windows runtime: capture-solve', () => {
  test.skip(process.platform !== 'win32', 'Windows-only; mac uses cfg-gated Rust runtime tests');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
  });

  test.afterEach(async () => {
    await h?.shutdown();
  });

  test('idle snapshot: clean state, real panel responsive, stealth applied, window dims correct', async () => {
    const state = await h.api.stateSnapshot();
    expect(state.stage).toBe('idle');
    expect(state.audio_active).toBe(false);
    expect(state.solving_flag).toBe(false);
    expect(state.last_screenshot_size).toBe(0);
    expect(state.audio_rounds_count).toBe(0);
    expect(state.solve_counter).toBe(0);

    const win = await h.api.windowSnapshot();
    expect(win.display_affinity_excluded).toBe(true);
    // WS_EX_LAYERED (0x80000) and WS_EX_TOOLWINDOW (0x00000080) must be set.
    expect(win.win_ex_style & 0x80000).toBe(0x80000);
    expect(win.win_ex_style & 0x00000080).toBe(0x00000080);
    // is_topmost is the explicit boolean view of WS_EX_TOPMOST — proves the
    // SetWindowPos(HWND_TOPMOST) inside apply_win32_stealth landed.
    expect(win.is_topmost).toBe(true);

    // §10 Win P0 #1: window dimensions must match the idle stage contract
    // (height_for_stage(Idle) = 48; tauri.conf.json width = 780).
    expect(win.logical_width).toBe(780);
    expect(win.logical_height).toBe(48);
    // First-run position from resolve_initial_position: top-center, y=24.
    // Harness writes a default config without last_x/last_y, so this is
    // deterministic.
    expect(win.outer_y).toBeGreaterThanOrEqual(0);
    expect(win.outer_y).toBeLessThanOrEqual(80);
  });

  test('capture stores screenshot and stays in pre-solve state', async () => {
    await h.page.evaluate(() => (window as any).electronAPI.capture());

    // Wait for the screenshot to actually land in InnerState. The frontend
    // may already have pushed `state.stage` to "thinking" via the optimistic
    // setStage('thinking') resize call, but `last_screenshot` is what proves
    // capture() actually ran.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    // Solve was not invoked yet, so solve_counter must still be 0 and
    // solving_flag must be false. The screenshot should still be cached
    // (solve consumes it via .take()).
    const state = await h.api.stateSnapshot();
    expect(state.solve_counter).toBe(0);
    expect(state.solving_flag).toBe(false);

    // The capture command logs to stderr — proves the IPC reached the
    // backend, not just that the JS adapter resolved.
    expect(h.stderr()).toContain('[cmd:capture] CALLED');
  });

  test('capture → solve → Complete with scripted mock LLM, hints + code_language propagate', async () => {
    // Stamp deep_thinking hint and a non-default code language so we can
    // assert these flow into the prompt the mock LLM sees.
    await h.page.evaluate(() => (window as any).electronAPI.setHints('deep_thinking: enabled'));
    await h.page.evaluate(() =>
      (window as any).electronAPI.setCodeLanguage('Rust'),
    );

    await h.api.setMockLlmProvider([
      { kind: 'token', text: '## Problem Analysis\n', delay_ms: 20 },
      { kind: 'token', text: 'fn main() {}\n', delay_ms: 20 },
      { kind: 'done', delay_ms: 10 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    // Stream completes within ~2s with our scripted timings.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 4_000,
      })
      .toBe(false);

    const after = await h.api.stateSnapshot();
    expect(after.solve_counter).toBe(1);
    expect(after.cancel_flag).toBe(false);
    // solve() consumed the screenshot — it should be drained back to 0.
    expect(after.last_screenshot_size).toBe(0);

    // The mock saw the payload — prove hints + code_language propagated.
    const captured = await h.api.capturedLlmCall();
    expect(captured).not.toBeNull();
    expect(captured!.image_b64_present).toBe(true);
    expect(captured!.code_language).toBe('Rust');
    expect(captured!.messages_json).toContain('deep_thinking: enabled');
  });

  test('clear() cancels in-flight solve and wipes per-session state', async () => {
    await h.api.setMockLlmProvider([
      // Slow stream so we have time to cancel mid-flight.
      { kind: 'token', text: 'a', delay_ms: 500 },
      { kind: 'token', text: 'b', delay_ms: 500 },
      { kind: 'token', text: 'c', delay_ms: 500 },
      { kind: 'done', delay_ms: 10 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    // Wait until solving_flag is true so we know the spawn happened.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(true);

    await h.page.evaluate(() => (window as any).electronAPI.clear());

    // After clear: in-flight stream cancelled, screenshot dropped, stage→Idle.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(false);

    const after = await h.api.stateSnapshot();
    expect(after.stage).toBe('idle');
    expect(after.last_screenshot_size).toBe(0);
    expect(after.audio_rounds_count).toBe(0);
    expect(after.round_counter).toBe(0);
  });

  test('F3 — cancel_solve interrupts an in-flight stream without resetting state', async () => {
    // clear() exercises the cancel pathway as part of a broader reset; this
    // test isolates cancel_solve itself. After cancel_solve the screenshot
    // is NOT dropped, audio_rounds are NOT cleared — only the in-flight
    // stream is asked to stop. Bound to the cancelSolve binding in
    // src-ui/src/bindings.ts (the production frontend has no caller yet but
    // the command surface is public and must keep behaving correctly).
    await h.api.setMockLlmProvider([
      // Slow stream so cancel_solve has a window to interrupt mid-flight.
      { kind: 'token', text: '## a', delay_ms: 400 },
      { kind: 'token', text: '## b', delay_ms: 400 },
      { kind: 'token', text: '## c', delay_ms: 400 },
      { kind: 'done', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);

    await h.page.evaluate(() => (window as any).electronAPI.solve());

    // Wait until the solve has actually started.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(true);

    // Call cancel_solve directly — not clear(). Production frontend doesn't
    // call this today, but the IPC surface must stay correct.
    await h.page.evaluate(() =>
      (window as any).__TAURI_INTERNALS__.invoke('cancel_solve'),
    );

    // solving_flag must drop within ~1 chunk boundary (client.rs polls the
    // cancel atomic at every chunk).
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 2_000,
      })
      .toBe(false);

    const after = await h.api.stateSnapshot();
    // Key difference from clear(): per-session state (audio_rounds,
    // round_counter, hints, code_language) is preserved. solve_counter was
    // already incremented at the start of solve() before cancel arrived.
    // last_screenshot was consumed by solve()'s .take() at the start of the
    // stream, so it's expected to be 0.
    expect(after.solve_counter).toBe(1);
    expect(after.audio_rounds_count).toBe(0);
    expect(after.round_counter).toBe(0);
    // cancel_flag stays TRUE until the next solve() resets it — commands.rs
    // intentionally leaves it sticky so a late-arriving chunk still aborts.
    expect(after.cancel_flag).toBe(true);

    // Follow-up solve should clear the cancel_flag and run normally.
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'ok', delay_ms: 5 },
      { kind: 'done', delay_ms: 5 },
    ]);
    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);
    await h.page.evaluate(() => (window as any).electronAPI.solve());
    // solve_counter increments at solve() entry (so it's 2 immediately); wait
    // for the stream to actually complete via solving_flag dropping back.
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 4_000,
      })
      .toBe(false);
    const recovered = await h.api.stateSnapshot();
    expect(recovered.solve_counter).toBe(2);
    expect(recovered.cancel_flag).toBe(false);
  });

  test('error event: solve without screenshot emits no_screenshot', async () => {
    // Hook the production onError adapter via window.electronAPI rather than
    // importing @tauri-apps/api/event directly — that import does not resolve
    // inside page.evaluate (no ESM module map at runtime in CDP-attached
    // pages). The adapter has been mounted by main.tsx before this point.
    await h.page.exposeFunction('__harness_record_error', (payload: any) => {
      (h as any).__lastError = payload;
    });
    await h.page.evaluate(() => {
      (window as any).electronAPI.onError((p: any) =>
        (window as any).__harness_record_error(p),
      );
    });

    // No prior capture(), so solve must short-circuit with the error event.
    await h.page.evaluate(() => (window as any).electronAPI.solve());

    await expect
      .poll(() => (h as any).__lastError ?? null, { timeout: 2_500 })
      .not.toBeNull();
    const err = (h as any).__lastError;
    // The adapter strips `code` and only forwards `{ message }`. Assert on
    // the exact message text from commands.rs::solve where last_screenshot
    // is None — proves the right backend branch fired.
    expect(err.message).toBe('Press the screenshot hotkey first');
  });
});
