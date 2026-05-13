// T2 Desktop Runtime E2E — Phase 2 P0 #B/G (audio mode + multi-round history).
//
// Drives the real anti-interview.exe through:
//   * audio_toggle on (mock ASR session installed)
//   * inject synthetic PCM into the live mpsc sender
//   * mock ASR emits a Final transcript
//   * audio_solve with that transcript runs through the mock LLM
//   * multi-round history accumulates; max_history_rounds clamps the slide
//
// The audio path on Windows uses WebAudio in production. The harness bypasses
// WebAudio by calling `e2e_inject_pcm` directly into the active ASR sender —
// proves the post-IPC pipeline (audio_chunk → asr_handle → mock ASR session)
// works without needing a real microphone in CI.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

test.describe('windows runtime: audio mode', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
  });

  test.afterEach(async () => {
    await h?.shutdown();
  });

  test('audio_toggle on installs mock session, PCM flows through to mock ASR', async () => {
    await h.api.setMockAsrProvider([
      // Empty script — we just need a session that accepts PCM. The mock
      // session forwards into the observed buffer regardless of events.
      { kind: 'closed', delay_ms: 5_000 },
    ]);

    const res = await h.page.evaluate(
      () => (window as any).electronAPI.audioToggle() as Promise<{ active: boolean }>,
    );
    expect(res.active).toBe(true);

    // After toggle on, state must reflect audio_active and the session must
    // be alive (asr_handle is Some(...)).
    await expect
      .poll(async () => (await h.api.stateSnapshot()).audio_active, { timeout: 2_000 })
      .toBe(true);

    // Inject 1600 samples (≈100 ms at 16 kHz) — must arrive in the mock
    // ASR's observed buffer because audio_toggle wired the production
    // sender to the mock session.
    const sampleCount = 1600;
    const samples = Array.from({ length: sampleCount }, (_, i) => (i % 32_768) - 16_384);
    const accepted = await h.api.injectPcm(samples);
    expect(accepted).toBe(sampleCount);

    await expect
      .poll(async () => h.api.observedPcmCount(), { timeout: 2_000 })
      .toBeGreaterThanOrEqual(sampleCount);
  });

  test('audio_solve commits a round, mock LLM sees prompt with current transcript', async () => {
    await h.api.setMockAsrProvider([
      { kind: 'final', text: 'hello world', delay_ms: 50 },
      { kind: 'closed', delay_ms: 100 },
    ]);
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'ack: hello world', delay_ms: 10 },
      { kind: 'done', delay_ms: 5 },
    ]);

    await h.page.evaluate(() => (window as any).electronAPI.audioToggle());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).audio_active, { timeout: 2_000 })
      .toBe(true);

    // Frontend would normally accumulate transcript-update events into a
    // string and pass it to audio_solve. The harness short-circuits by
    // passing the transcript directly — exercises the same backend code.
    await h.page.evaluate(() =>
      (window as any).electronAPI.audioSolve('hello world'),
    );

    await expect
      .poll(async () => (await h.api.stateSnapshot()).round_counter, { timeout: 4_000 })
      .toBe(1);
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, { timeout: 4_000 })
      .toBe(false);

    const after = await h.api.stateSnapshot();
    expect(after.audio_rounds_count).toBe(1);
    expect(after.solve_counter).toBe(1);

    const captured = await h.api.capturedLlmCall();
    expect(captured).not.toBeNull();
    // No screenshot in the audio path.
    expect(captured!.image_b64_present).toBe(false);
    // Prompt for current round must include the transcript text.
    expect(captured!.messages_json).toContain('hello world');
  });

  test('multi-round audio: history slides at max_history_rounds=2', async () => {
    // Cap the history window at 2 prior rounds.
    await h.page.evaluate(() =>
      (window as any).electronAPI.setMaxHistoryRounds(2),
    );

    // Install mock ASR before audio_toggle — otherwise the harness falls
    // back to the real VolcanoArkProvider with the harness's fake keys and
    // the WSS handshake returns 401 Unauthorized.
    await h.api.setMockAsrProvider([{ kind: 'closed', delay_ms: 60_000 }]);

    await h.page.evaluate(() => (window as any).electronAPI.audioToggle());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).audio_active, { timeout: 2_000 })
      .toBe(true);

    const runRound = async (transcript: string) => {
      await h.api.setMockLlmProvider([
        { kind: 'token', text: 'ok', delay_ms: 5 },
        { kind: 'done', delay_ms: 5 },
      ]);
      await h.page.evaluate(
        (t) => (window as any).electronAPI.audioSolve(t),
        transcript,
      );
      await expect
        .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
          timeout: 4_000,
        })
        .toBe(false);
      return await h.api.capturedLlmCall();
    };

    // Round 1 — no history yet, prompt only contains current transcript.
    const cap1 = await runRound('first transcript');
    expect(cap1!.messages_json).toContain('first transcript');
    // No prior round substring should leak.
    expect(cap1!.messages_json).not.toContain('zeroth transcript');

    // Round 2 — history = [round 1]. Prompt should reference round 1.
    const cap2 = await runRound('second transcript');
    expect(cap2!.messages_json).toContain('first transcript');
    expect(cap2!.messages_json).toContain('second transcript');

    // Round 3 — history = [round 1, round 2]. Both present.
    const cap3 = await runRound('third transcript');
    expect(cap3!.messages_json).toContain('first transcript');
    expect(cap3!.messages_json).toContain('second transcript');
    expect(cap3!.messages_json).toContain('third transcript');

    // Round 4 — history = [round 2, round 3] (round 1 slid out at max=2).
    const cap4 = await runRound('fourth transcript');
    expect(cap4!.messages_json).not.toContain('first transcript');
    expect(cap4!.messages_json).toContain('second transcript');
    expect(cap4!.messages_json).toContain('third transcript');
    expect(cap4!.messages_json).toContain('fourth transcript');

    const finalState = await h.api.stateSnapshot();
    expect(finalState.audio_rounds_count).toBe(4);
    expect(finalState.solve_counter).toBe(4);
    expect(finalState.round_counter).toBe(4);
  });

  test('F4 — full audio path: transcript-update → React accumulation → solve button → mock LLM sees joined transcript', async () => {
    // The other audio tests short-circuit by calling audioSolve('hello world')
    // directly. This one walks the production journey end-to-end:
    //   mock ASR emits partial+final → useTranscriptRounds accumulates the
    //   segments into React state → user clicks the Solve button → handleSolve
    //   reads currentSegmentsRef and submits the joined transcript.
    // A regression in the hook's append/overwrite logic would surface here
    // but not in the short-circuit test.

    await h.api.setMockAsrProvider([
      { kind: 'partial', text: 'hel', delay_ms: 30 },
      { kind: 'final',   text: 'hello', delay_ms: 30 },
      { kind: 'partial', text: ' wor', delay_ms: 30 },
      { kind: 'final',   text: ' world', delay_ms: 30 },
      { kind: 'closed',  delay_ms: 30_000 },
    ]);
    await h.api.setMockLlmProvider([
      { kind: 'token', text: 'ack', delay_ms: 10 },
      { kind: 'done', delay_ms: 5 },
    ]);

    // Click the production mic button so handleAudioToggle runs and flips
    // React's audioActive state — directly invoking electronAPI.audioToggle
    // would update the backend but skip the React side, so the AudioPanel
    // (gated on audioActive) never mounts and segments never render.
    await h.page.locator('.topbar-btn').filter({ hasText: '音频' }).click();
    await expect
      .poll(async () => (await h.api.stateSnapshot()).audio_active, { timeout: 3_000 })
      .toBe(true);

    // Wait for the segment text to settle on the accumulated value — proves
    // useTranscriptRounds appended partial + final from the same speaker.
    await h.page.waitForSelector('.audio-segment-text', { timeout: 4_000 });
    await expect
      .poll(
        async () =>
          (await h.page.locator('.audio-segment-text').first().textContent())?.trim(),
        { timeout: 4_000 },
      )
      .toBe('hello world');

    // Trigger handleSolveWithReset via the production Solve button — NOT via
    // electronAPI.audioSolve directly. This proves handleSolve reads from
    // currentSegmentsRef and forms the transcript string the right way.
    await h.page.locator('.topbar-btn.resolve-cta').click();

    await expect
      .poll(async () => (await h.api.stateSnapshot()).solve_counter, {
        timeout: 4_000,
      })
      .toBe(1);
    await expect
      .poll(async () => (await h.api.stateSnapshot()).solving_flag, {
        timeout: 4_000,
      })
      .toBe(false);

    const captured = await h.api.capturedLlmCall();
    expect(captured).not.toBeNull();
    // Real production transcript reached the LLM payload through React state.
    expect(captured!.messages_json).toContain('hello world');
    expect(captured!.image_b64_present).toBe(false);
  });

  test('audio_toggle off tears down the session', async () => {
    await h.api.setMockAsrProvider([{ kind: 'closed', delay_ms: 10_000 }]);

    let res = await h.page.evaluate(
      () => (window as any).electronAPI.audioToggle() as Promise<{ active: boolean }>,
    );
    expect(res.active).toBe(true);

    res = await h.page.evaluate(
      () => (window as any).electronAPI.audioToggle() as Promise<{ active: boolean }>,
    );
    expect(res.active).toBe(false);

    const after = await h.api.stateSnapshot();
    expect(after.audio_active).toBe(false);

    // After teardown, e2e_inject_pcm must reject because no session is alive.
    await expect(h.api.injectPcm([0, 0, 0])).rejects.toThrow(/no_active_asr_session/);
  });
});
