// AudioWorklet PCM processor — Float32 → Int16 LE at the AudioContext rate.
//
// Pattern ported verbatim from InstantAnswer, where it has been verified to
// work on macOS WKWebView. The AudioContext is created with
// { sampleRate: 16000 } in usePCMCapture.ts; WebKit (and WebView2 on Windows)
// resamples the mic stream into the context rate at the MediaStreamSource
// boundary, so this processor does not need to downsample itself. The earlier
// in-worklet linear-interp resampler attempted to work around a suspected
// macOS bug, but it produced silence / zero PCM on Mac and contradicted
// InstantAnswer's known-good behaviour — so we keep this pass-through simple.
class PCMProcessor extends AudioWorkletProcessor {
  process(inputs) {
    const input = inputs[0];
    if (input && input[0]) {
      const float32 = input[0];
      const int16 = new Int16Array(float32.length);
      for (let i = 0; i < float32.length; i++) {
        const s = Math.max(-1, Math.min(1, float32[i]));
        int16[i] = s < 0 ? s * 0x8000 : s * 0x7fff;
      }
      this.port.postMessage(int16.buffer, [int16.buffer]);
    }
    return true;
  }
}
registerProcessor('pcm-processor', PCMProcessor);
