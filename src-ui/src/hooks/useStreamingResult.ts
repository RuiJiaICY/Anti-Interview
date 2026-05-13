/**
 * useStreamingResult — Handles SSE stream chunk accumulation via ref + rAF batching.
 *
 * Accumulates chunks in a ref (zero re-renders), flushes to React state
 * on each animation frame (~60fps). On done, marks the round as complete.
 */

import { useEffect, useRef } from 'react';
import type { AudioRound } from '../types';

export function useStreamingResult(
  setCompletedRounds: React.Dispatch<React.SetStateAction<AudioRound[]>>
) {
  const streamBufferRef = useRef<{ roundNumber: number; text: string; done: boolean }>({ roundNumber: 0, text: '', done: false });
  const rafRef = useRef<number | null>(null);
  /** Track active solveId to ignore stale chunks from cancelled requests. */
  const activeSolveIdRef = useRef<number | null>(null);

  /** Reset solve tracking — must be called on clear() to prevent stale chunk lock-in */
  const resetSolveTracking = () => {
    activeSolveIdRef.current = null;
    streamBufferRef.current = { roundNumber: 0, text: '', done: false };
  };

  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;

    let chunkCount = 0;

    const flushStreamBuffer = () => {
      rafRef.current = null;
      const { roundNumber, text, done } = streamBufferRef.current;
      if (!roundNumber) return;

      // P3-18 fix: use findIndex for precise single-round update instead of mapping all rounds
      if (text) {
        const pendingText = text;
        streamBufferRef.current.text = '';
        setCompletedRounds((rounds) => {
          const idx = rounds.findIndex((r) => r.roundNumber === roundNumber);
          if (idx === -1) return rounds;
          const updated = [...rounds];
          updated[idx] = { ...updated[idx], streamingText: updated[idx].streamingText + pendingText };
          return updated;
        });
      }

      if (done) {
        streamBufferRef.current = { roundNumber: 0, text: '', done: false };
        activeSolveIdRef.current = null;
        setCompletedRounds((rounds) => {
          const idx = rounds.findIndex((r) => r.roundNumber === roundNumber);
          if (idx === -1) return rounds;
          const updated = [...rounds];
          updated[idx] = { ...updated[idx], llmResult: { analysis: '', solution: '', key_points: '' } };
          return updated;
        });
      }
    };

    const cleanup = api.onStreamChunk(({ roundNumber, chunk, done, solveId }) => {
      if (roundNumber === 0) return;

      // Lock to solveId on first chunk; ignore stale chunks from prior solves
      if (activeSolveIdRef.current === null && solveId !== undefined) {
        activeSolveIdRef.current = solveId;
      }
      if (solveId !== undefined && solveId !== activeSolveIdRef.current) return;

      chunkCount++;
      if (chunkCount === 1) console.log(`[stream-renderer] First chunk for Round ${roundNumber} (solveId=${solveId})`);
      if (done) console.log(`[stream-renderer] Done for Round ${roundNumber} after ${chunkCount} chunks`);

      streamBufferRef.current.roundNumber = roundNumber;
      if (chunk) streamBufferRef.current.text += chunk;
      if (done) streamBufferRef.current.done = true;

      if (!rafRef.current) {
        rafRef.current = requestAnimationFrame(flushStreamBuffer);
      }

      if (done) {
        if (rafRef.current) cancelAnimationFrame(rafRef.current);
        flushStreamBuffer();
      }
    });

    return () => {
      cleanup();
      if (rafRef.current) cancelAnimationFrame(rafRef.current);
    };
  }, [setCompletedRounds]);

  return { resetSolveTracking };
}
