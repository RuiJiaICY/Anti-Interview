/**
 * useAudioCapture — Thin orchestrator that composes sub-hooks:
 *   - usePCMCapture: mic capture + AudioWorklet + chunk sending
 *   - useTranscriptRounds: transcript segments + round commit + segment removal
 *   - useStreamingResult: SSE stream chunk accumulation via ref + rAF
 */

import { usePCMCapture } from './usePCMCapture';
import { useTranscriptRounds } from './useTranscriptRounds';
import { useStreamingResult } from './useStreamingResult';

export function useAudioCapture(active: boolean) {
  usePCMCapture(active);

  const {
    completedRounds, setCompletedRounds,
    currentSegments,
    clearAll: clearTranscripts, removeCurrentSegment,
  } = useTranscriptRounds();

  const { resetSolveTracking } = useStreamingResult(setCompletedRounds);

  // clearAll must reset BOTH transcript state AND streaming solve tracking
  const clearAll = () => {
    clearTranscripts();
    resetSolveTracking();
  };

  return { completedRounds, currentSegments, clearAll, removeCurrentSegment };
}
