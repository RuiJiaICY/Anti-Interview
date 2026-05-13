import { useEffect, useRef } from 'react';
import type { AppStage, StructuredResult } from '../types';
import type { ThinkingStage } from '../components/ThinkingPanel';

interface IpcCallbacks {
  setStage: (s: AppStage) => void;
  setStatus: (s: string) => void;
  setStatusType: (s: 'ready' | 'thinking' | 'error') => void;
  setThinkingStage: (s: ThinkingStage) => void;
  setScreenshot: (s: string | null) => void;
  setResult: (r: StructuredResult | null) => void;
  setProcessingTime: (t: number | null) => void;
  handleAudioToggle: () => void;
  handleSolve: () => void;
  handleDeleteLastSegment?: () => void;
  audioActive: boolean;
  clearAudio?: () => void;
  showToast?: (text: string, level: 'error' | 'warning' | 'info' | 'accent') => void;
  clearStreamingText?: () => void;
  /** When true, suppress window stage changes (Settings panel is open). */
  settingsOpen?: boolean;
}

/** Map raw error codes/messages to user-friendly Chinese text.
 *  Backend sends various formats: exact code, JSON-wrapped, or full error strings.
 *  Use includes() for robust matching across all formats. */
function mapErrorMessage(message: string): string {
  // Backend sends Chinese-only message text (no embedded code), so match the
  // distinctive Chinese substring rather than the code identifier.
  if (message.includes('no_api_key') || message.includes('LLM API Key'))   return '请在设置中配置 LLM API Key';
  if (message.includes('no_asr_key') || message.includes('ASR Access Token')) return '请在设置中配置 ASR Access Token';
  if (message.includes('FREE_CALLS_EXHAUSTED'))  return '免费次数已用完，请输入激活码';
  if (message.includes('CREDITS_EXHAUSTED'))      return '额度已用完，请续费';
  if (message.includes('SESSION_EXPIRED'))         return '会话已过期，正在重新连接...';
  if (message.includes('PLAN_EXPIRED'))            return '套餐已过期，请购买新激活码';
  if (message.includes('NO_SESSION'))              return '会话丢失，正在重新获取...';
  if (message.includes('MODEL_NOT_ALLOWED'))       return '当前套餐不支持此模型';
  if (message.includes('SCREENSHOT_TOO_LARGE'))    return '截图文件过大，请缩小截图区域';
  if (message.includes('VOICE_SESSION_EXPIRED'))   return '语音会话已过期，请重新开启';
  if (message.includes('VOICE_SESSION_MISMATCH'))  return '语音会话异常，请重新开启';
  if (/network|ECONNREFUSED|ENOTFOUND|ETIMEDOUT|fetch failed/i.test(message)) {
    return '网络连接失败，请检查网络';
  }
  if (/timeout|timed?\s*out/i.test(message))       return '请求超时，请重试';
  if (/502|503|Bad Gateway|Service Unavailable/i.test(message)) return '服务暂时不可用，请稍后重试';
  if (/401|Unauthorized/i.test(message))           return '认证失败，正在重新连接...';
  if (/LLM.*error|upstream/i.test(message))        return 'AI 服务异常，请重试';
  // Fallback: truncate long raw messages
  if (message.length > 30) return '操作失败，请重试';
  return message;
}

/** Registers all main-process IPC event listeners. Extracted from App useEffect. */
export function useIpcEvents(cbs: IpcCallbacks) {
  const thinkingStartRef = useRef<number | null>(null);
  const audioToggleRef = useRef(cbs.handleAudioToggle);
  audioToggleRef.current = cbs.handleAudioToggle;
  const solveRef = useRef(cbs.handleSolve);
  solveRef.current = cbs.handleSolve;
  const audioActiveRef = useRef(cbs.audioActive);
  audioActiveRef.current = cbs.audioActive;
  const clearAudioRef = useRef(cbs.clearAudio);
  clearAudioRef.current = cbs.clearAudio;
  const deleteLastSegRef = useRef(cbs.handleDeleteLastSegment);
  deleteLastSegRef.current = cbs.handleDeleteLastSegment;
  const showToastRef = useRef(cbs.showToast);
  showToastRef.current = cbs.showToast;
  const settingsOpenRef = useRef(cbs.settingsOpen ?? false);
  settingsOpenRef.current = cbs.settingsOpen ?? false;

  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;

    const cleanups: Array<() => void> = [];

    // Helper: only resize window if Settings panel is NOT open.
    // React state is always updated; only the window setStage IPC is gated.
    const setWindowStage = (s: string) => {
      if (!settingsOpenRef.current) api.setStage(s);
    };

    cleanups.push(api.onStateChange(({ state }) => {
      if (state === 'capturing') {
        cbs.setStatus('Capturing...');
        cbs.setStatusType('thinking');
        cbs.clearStreamingText?.();
        if (!audioActiveRef.current) {
          cbs.setThinkingStage('capturing');
        }
        thinkingStartRef.current = Date.now();
        cbs.setProcessingTime(null);
      } else if (state === 'captured') {
        cbs.setStatus('Captured');
        cbs.setStatusType('ready');
        if (audioActiveRef.current) {
          // Audio mode: keep audio panel height, just update status text
        } else {
          cbs.setStage('captured');
          cbs.setThinkingStage('capturing');
          setWindowStage('thinking');
        }
      } else if (state === 'extracting') {
        cbs.setStage('thinking');
        cbs.setStatus('Extracting...');
        cbs.setStatusType('thinking');
        cbs.setThinkingStage('extracting');
        if (!thinkingStartRef.current) thinkingStartRef.current = Date.now();
        setWindowStage('thinking');
      } else if (state === 'thinking') {
        cbs.setStage('thinking');
        cbs.setStatus('Thinking...');
        cbs.setStatusType('thinking');
        cbs.setThinkingStage('analyzing');
        setWindowStage(audioActiveRef.current ? 'audio' : 'thinking');
      } else if (state === 'complete') {
        cbs.setThinkingStage('done');
        if (thinkingStartRef.current) {
          cbs.setProcessingTime((Date.now() - thinkingStartRef.current) / 1000);
        }
        cbs.setScreenshot(null);
        cbs.setStage('complete');
        cbs.setStatus('Done');
        cbs.setStatusType('ready');
        setWindowStage(audioActiveRef.current ? 'audio' : 'complete');
      } else if (state === 'idle') {
        cbs.setStage('idle');
        cbs.setStatus('Ready');
        cbs.setStatusType('ready');
        cbs.setThinkingStage('capturing');
        if (audioActiveRef.current) {
          setWindowStage('audio');
        } else {
          setWindowStage('idle');
        }
      }
    }));

    cleanups.push(api.onScreenshot(({ image_b64 }) => cbs.setScreenshot(image_b64)));

    cleanups.push(api.onError(({ message }) => {
      const mapped = mapErrorMessage(message);
      cbs.setStatus(mapped);
      cbs.setStatusType('error');
      cbs.setStage('idle');
      setWindowStage(audioActiveRef.current ? 'audio' : 'idle');
      // Show toast for prominent notification
      if (cbs.showToast) {
        cbs.showToast(mapped, 'error');
      }
    }));

    cleanups.push(api.onStatus(({ text }) => {
      cbs.setStatus(text);
    }));

    // Audio result is now handled by useAudioCapture hook (round-aware)

    cleanups.push(api.onHotkey((action) => {
      if (action === 'capture') {
        // Tauri: capture triggered via hotkey (Electron does this in backend directly)
        api.capture();
      } else if (action === 'toggle_overlay') {
        api.toggleVisibility();
      } else if (action === 'clear') {
        cbs.setStage('idle');
        cbs.setScreenshot(null);
        cbs.setResult(null);
        cbs.setStatus('Ready');
        cbs.setStatusType('ready');
        cbs.setThinkingStage('capturing');
        cbs.setProcessingTime(null);
        cbs.clearStreamingText?.();
        clearAudioRef.current?.();
        setWindowStage(audioActiveRef.current ? 'audio' : 'idle');
      } else if (action === 'scroll_up' || action === 'scroll_down') {
        const panel = document.querySelector('.settings-panel')
          || document.querySelector('.result-panel')
          || document.querySelector('.audio-panel');
        if (panel) {
          // Use 'instant' so scroll rate stays consistent when key is held down.
          // 'smooth' accumulates animations on rapid repeat, causing acceleration.
          panel.scrollBy({ top: action === 'scroll_up' ? -80 : 80, behavior: 'instant' as ScrollBehavior });
        }
      } else if (action === 'toggle_theme') {
        document.documentElement.classList.toggle('light');
      } else if (action === 'solve') {
        solveRef.current();
      } else if (action === 'audio_toggle') {
        audioToggleRef.current();
      } else if (action === 'delete_last_segment') {
        deleteLastSegRef.current?.();
      } else if (action === 'move_up') {
        api.moveWindow(0, -30);
      } else if (action === 'move_down') {
        api.moveWindow(0, 30);
      } else if (action === 'move_left') {
        api.moveWindow(-30, 0);
      } else if (action === 'move_right') {
        api.moveWindow(30, 0);
      }
    }));

    return () => {
      cleanups.forEach((fn) => fn());
    };
  }, []);
}
