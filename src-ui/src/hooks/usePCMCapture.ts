/**
 * usePCMCapture — captures mic audio as PCM Int16 LE at 16 kHz and sends
 * chunks via IPC. Pattern matches InstantAnswer.
 *
 * Platform notes:
 *   - Windows: this hook is the only mic source. AudioWorklet on WebView2
 *     fires reliably and feeds the audio_chunk IPC.
 *   - macOS: the Rust side starts a cpal capture in audio_toggle and pushes
 *     PCM directly into the same channel. This hook still arms its WebAudio
 *     pipeline; whether AudioWorklet delivers samples or not on a given
 *     WKWebView build is irrelevant — cpal is the source of truth on Mac.
 */

import { useCallback, useEffect, useRef } from 'react';

const CHUNK_INTERVAL_MS = 200;
const TARGET_SAMPLE_RATE = 16000;

export function usePCMCapture(active: boolean) {
  const micStreamRef = useRef<MediaStream | null>(null);
  const audioContextRef = useRef<AudioContext | null>(null);
  const workletNodeRef = useRef<AudioWorkletNode | null>(null);
  const pcmBufferRef = useRef<number[]>([]);
  const chunkTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const startPCMCapture = useCallback(async () => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, sampleRate: TARGET_SAMPLE_RATE },
      });
      micStreamRef.current = stream;

      const ctx = new AudioContext({ sampleRate: TARGET_SAMPLE_RATE });
      audioContextRef.current = ctx;
      const source = ctx.createMediaStreamSource(stream);

      // Use relative path — '/pcm-processor.js' fails in packaged app (file:// protocol)
      // new URL resolves relative to the current HTML file location
      const processorUrl = new URL('./pcm-processor.js', window.location.href).href;
      await ctx.audioWorklet.addModule(processorUrl);
      const workletNode = new AudioWorkletNode(ctx, 'pcm-processor');
      workletNodeRef.current = workletNode;

      workletNode.port.onmessage = (e) => {
        const int16 = new Int16Array(e.data as ArrayBuffer);
        for (let i = 0; i < int16.length; i++) {
          pcmBufferRef.current.push(int16[i]);
        }
      };

      const silentGain = ctx.createGain();
      silentGain.gain.value = 0;
      source.connect(workletNode);
      workletNode.connect(silentGain);
      silentGain.connect(ctx.destination);

      chunkTimerRef.current = setInterval(() => {
        const buf = pcmBufferRef.current;
        if (buf.length > 0) {
          pcmBufferRef.current = [];
          window.electronAPI?.sendAudioChunk(buf);
        }
      }, CHUNK_INTERVAL_MS);
    } catch (err) {
      const msg = (err as Error).message || String(err);
      console.error('[audio] PCM capture error:', msg);
      // console.error already forwards to Rust via main.tsx override
    }
  }, []);

  const stopAll = useCallback(() => {
    if (chunkTimerRef.current) { clearInterval(chunkTimerRef.current); chunkTimerRef.current = null; }
    workletNodeRef.current?.disconnect();
    workletNodeRef.current = null;
    micStreamRef.current?.getTracks().forEach((t) => t.stop());
    micStreamRef.current = null;
    audioContextRef.current?.close().catch(() => {});
    audioContextRef.current = null;
    pcmBufferRef.current = [];
  }, []);

  useEffect(() => {
    if (active) {
      startPCMCapture();
    } else {
      stopAll();
    }
    return () => { stopAll(); };
  }, [active, startPCMCapture, stopAll]);
}
