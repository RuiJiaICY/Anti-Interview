// T2 Desktop Runtime E2E — §5.2 D1 get_event_log.
//
// The harness records every stage-changed / screenshot-captured /
// stream-chunk / stream-done / round-committed / transcript-update / error
// event with a sequence number. This spec proves:
//
//   1. capture() actually fires `screenshot-captured` AND `stage-changed`,
//      in that order, with the right payload.
//   2. audio_solve() emits `round-committed` STRICTLY BEFORE the first
//      `stream-chunk` for that round — the frontend's useStreamingResult
//      depends on this ordering to allocate the round entry first.
//   3. solve() emits `stream-chunk` frames with monotonically increasing
//      seq values and a terminal `stream-done` (or comparable).
//   4. `error` events surface in the log with their full payload (incl. code).

import { test, expect } from '@playwright/test';
import { launchHarness, type EventEntry, type RuntimeHarness } from '../harness/binary';

function parsePayload(e: EventEntry): any {
  // Tauri delivers the payload as a JSON string — sometimes double-encoded.
  try {
    return JSON.parse(e.payload_json);
  } catch {
    return e.payload_json;
  }
}
function firstOf(events: EventEntry[], name: string): EventEntry | undefined {
  return events.find((e) => e.name === name);
}
function allOf(events: EventEntry[], name: string): EventEntry[] {
  return events.filter((e) => e.name === name);
}

test.describe('windows runtime: event log ordering', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
    // resetRuntimeState clears the event log, but listeners fire for
    // unrelated boot-time emits (e.g. early stage-changed) — drop those.
    await h.api.clearEventLog();
  });

  test.afterEach(async () => {
    if (h) await h.shutdown();
  });

  test('capture() emits screenshot-captured then stage-changed:captured', async () => {
    await h.page.evaluate(() => (window as any).electronAPI.capture());

    // Wait for both events to land.
    await expect
      .poll(async () => (await h.api.eventLog()).filter((e) => e.name === 'screenshot-captured').length, {
        timeout: 5_000,
      })
      .toBeGreaterThan(0);

    const log = await h.api.eventLog();
    const shot = firstOf(log, 'screenshot-captured');
    const stage = log
      .filter((e) => e.name === 'stage-changed')
      .find((e) => parsePayload(e) === 'captured');
    expect(shot).toBeTruthy();
    expect(stage).toBeTruthy();
    // Backend emits screenshot-captured BEFORE stage-changed (commands.rs).
    expect(shot!.seq).toBeLessThan(stage!.seq);

    // Payload contains imageB64.
    const payload = parsePayload(shot!);
    expect(typeof payload.imageB64).toBe('string');
    expect(payload.imageB64.length).toBeGreaterThan(1000);
  });

  test('audio_solve emits round-committed strictly before first stream-chunk of that round', async () => {
    await h.api.setMockAsrProvider([{ kind: 'closed', delay_ms: 30_000 }]);
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'piece1 ', delay_ms: 20 },
      { kind: 'token', text: 'piece2', delay_ms: 20 },
      { kind: 'done', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.audioToggle());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).audio_active, { timeout: 2_000 })
      .toBe(true);

    await h.page.evaluate(() =>
      (window as any).electronAPI.audioSolve('hello there'),
    );
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, { timeout: 4_000 })
      .toBe(false);

    const log = await h.api.eventLog();
    const committed = firstOf(log, 'round-committed');
    const firstChunk = log.find(
      (e) => e.name === 'stream-chunk' && parsePayload(e).roundNumber === 1,
    );
    expect(committed, 'round-committed must fire').toBeTruthy();
    expect(firstChunk, 'first stream-chunk must fire').toBeTruthy();
    // The invariant: useStreamingResult cannot write tokens into a round
    // entry that hasn't been allocated yet.
    expect(committed!.seq).toBeLessThan(firstChunk!.seq);

    // Sanity: all chunks for round 1 have monotonically increasing seq.
    const r1Chunks = log
      .filter((e) => e.name === 'stream-chunk' && parsePayload(e).roundNumber === 1)
      .map((e) => e.seq);
    for (let i = 1; i < r1Chunks.length; i++) {
      expect(r1Chunks[i]).toBeGreaterThan(r1Chunks[i - 1]);
    }
  });

  test('solve() with scripted error surfaces an `error` event with the model message', async () => {
    await h.api.setMockLlmProvider([
      { kind: 'token', text: '## start\n', delay_ms: 5 },
      { kind: 'error', message: 'simulated upstream 503', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).last_screenshot_size, {
        timeout: 5_000,
      })
      .toBeGreaterThan(1000);
    await h.page.evaluate(() => (window as any).electronAPI.solve());

    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, { timeout: 4_000 })
      .toBe(false);

    const log = await h.api.eventLog();
    const errors = allOf(log, 'error');
    expect(errors.length).toBeGreaterThan(0);
    // The emitted payload should be { code: "model", message: "..." }.
    const payload = parsePayload(errors[0]);
    expect(payload.code).toBe('model');
    expect(payload.message).toContain('simulated upstream 503');
  });

  test('clear_event_log empties the buffer without resetting other state', async () => {
    await h.page.evaluate(() => (window as any).electronAPI.capture());
    await expect
      .poll(async () => (await h.api.eventLog()).length, { timeout: 5_000 })
      .toBeGreaterThan(0);

    await h.api.clearEventLog();
    const after = await h.api.eventLog();
    expect(after.length).toBe(0);

    // State preserved (last_screenshot still cached).
    const state = await h.api.stateSnapshot();
    expect(state.last_screenshot_size).toBeGreaterThan(0);
  });
});
