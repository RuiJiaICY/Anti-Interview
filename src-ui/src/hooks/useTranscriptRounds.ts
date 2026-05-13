/**
 * useTranscriptRounds — Manages transcript segments and conversation rounds.
 *
 * Listens for: onTranscriptUpdate, onRoundCommitted
 * Provides: completedRounds, currentSegments, segment removal
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import type { TranscriptSegment, AudioRound } from '../types';

export function useTranscriptRounds() {
  const [completedRounds, setCompletedRounds] = useState<AudioRound[]>([]);
  const [currentSegments, setCurrentSegments] = useState<TranscriptSegment[]>([]);
  const accumulatedRef = useRef('');

  // --- Transcript updates from main process ---
  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;
    accumulatedRef.current = '';

    const cleanup = api.onTranscriptUpdate((segment: TranscriptSegment) => {
      const prevAccumulated = accumulatedRef.current;

      setCurrentSegments((prev) => {
        const lastIdx = prev.length - 1;
        if (lastIdx < 0) {
          if (segment.isFinal) accumulatedRef.current = segment.text;
          return [segment];
        }
        const last = prev[lastIdx];
        if (last.speaker !== segment.speaker) {
          accumulatedRef.current = segment.isFinal ? segment.text : '';
          return [...prev, segment];
        }
        const copy = [...prev];
        if (segment.isFinal) {
          const newAccumulated = prevAccumulated ? prevAccumulated + segment.text : segment.text;
          accumulatedRef.current = newAccumulated;
          copy[lastIdx] = { ...segment, text: newAccumulated, isFinal: true };
        } else {
          const display = prevAccumulated + segment.text;
          copy[lastIdx] = { ...segment, text: display, isFinal: false };
        }
        return copy;
      });
    });
    return cleanup;
  }, []);

  // --- Round committed events ---
  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;

    const cleanup = api.onRoundCommitted(({ roundNumber }) => {
      setCurrentSegments((prev) => {
        const finalSegments = prev.filter((s) => s.isFinal && s.text.trim());
        // Always create the round — even with no transcript (screenshot-only).
        // useStreamingResult needs this entry to write streaming chunks into.
        const newRound: AudioRound = {
          roundNumber,
          segments: finalSegments,
          llmResult: null,
          resultMeta: null,
          streamingText: '',
        };
        setCompletedRounds((rounds) => [...rounds, newRound]);
        accumulatedRef.current = '';
        return [];
      });
    });
    return cleanup;
  }, []);

  // --- Actions ---

  const clearAll = useCallback(() => {
    setCurrentSegments([]);
    setCompletedRounds([]);
    accumulatedRef.current = '';
  }, []);

  const removeCurrentSegment = useCallback((index: number) => {
    setCurrentSegments((prev) => {
      const finals = prev.filter((s) => s.isFinal && s.text.trim());
      if (index < 0 || index >= finals.length) return prev;
      let finalCount = -1;
      const newArr = prev.filter((s) => {
        if (s.isFinal && s.text.trim()) {
          finalCount++;
          return finalCount !== index;
        }
        return true;
      });
      accumulatedRef.current = '';
      return newArr;
    });
  }, []);

  return {
    completedRounds, setCompletedRounds,
    currentSegments,
    clearAll, removeCurrentSegment,
  };
}
