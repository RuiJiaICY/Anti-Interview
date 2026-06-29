import { useState, useCallback, useEffect, useRef } from 'react';
import type { AppStage, StructuredResult } from './types';
import { ErrorBoundary } from './components/ErrorBoundary';
import { TopBar, type Toast } from './components/TopBar';
import { ThinkingPanel } from './components/ThinkingPanel';
import type { ThinkingStage } from './components/ThinkingPanel';
import { ResultPanel } from './components/ResultPanel';
import { AudioPanel } from './components/AudioPanel';
import { SettingsPanel } from './components/SettingsPanel';
import { useAudioCapture } from './hooks/useAudioCapture';
import { useIpcEvents } from './hooks/useIpcEvents';
import { registerGlobalShortcuts } from './lib/shortcuts';
import { resetClickThroughState } from './components/MouseEventTracker';

/** Maps AppStage to window stage name for setStage IPC. */
const STAGE_MAP: Record<AppStage, string> = {
  idle: 'idle', captured: 'thinking', thinking: 'thinking', complete: 'complete',
};

/** Status key → Chinese display text. */
const STATUS_ZH: Record<string, string> = {
  'Ready': '就绪',
  'Thinking...': '思考中...',
  'Done': '完成',
  'Connecting...': '连接中...',
  'Offline': '离线',
  'Captured': '已截图',
  'Capturing...': '截图中...',
  'Extracting...': '提取中...',
};

export default function App() {
  // Screenshot workflow state
  const [stage, setStage] = useState<AppStage>('idle');
  const [screenshot, setScreenshot] = useState<string | null>(null);
  const [result, setResult] = useState<StructuredResult | null>(null);
  const [appStatus, setAppStatus] = useState<{ text: string; type: 'ready' | 'thinking' | 'error' }>({ text: 'Ready', type: 'ready' });
  // Convenience setters for backwards-compatible callback signatures
  const setStatus = useCallback((s: string) => setAppStatus(prev => ({ ...prev, text: s })), []);
  const setStatusType = useCallback((t: 'ready' | 'thinking' | 'error') => setAppStatus(prev => ({ ...prev, type: t })), []);
  const [panelVisible, setPanelVisible] = useState(true);
  const [thinkingStage, setThinkingStage] = useState<ThinkingStage>('capturing');
  const [processingTime, setProcessingTime] = useState<number | null>(null);

  // Settings panel
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [programmingLanguage, setProgrammingLanguage] = useState('python');
  const [maxHistoryRounds, setMaxHistoryRounds] = useState(5);

  // Toast notification (temporary overlay on TopBar status area)
  const [toast, setToast] = useState<Toast | null>(null);
  const toastTimerRef = useRef<ReturnType<typeof setTimeout>>();
  const showToast = useCallback((text: string, level: Toast['level'] = 'info') => {
    setToast({ text, level });
    clearTimeout(toastTimerRef.current);
    toastTimerRef.current = setTimeout(() => setToast(null), 3000);
  }, []);

  // Auto-clear status text 3 seconds after each update
  useEffect(() => {
    if (!appStatus.text) return;
    const timer = setTimeout(() => {
      setAppStatus({ text: '', type: 'ready' });
    }, 3000);
    return () => clearTimeout(timer);
  }, [appStatus.text]);

  // Screenshot streaming state (roundNumber=-1 sentinel)
  const [screenshotStreamingText, setScreenshotStreamingText] = useState('');
  const [screenshotStreamDone, setScreenshotStreamDone] = useState(false);
  const screenshotStreamBuf = useRef('');

  // Deep thinking toggle (default: off, Ctrl+T)
  const [deepThinking, setDeepThinking] = useState(false);

  // Audio state
  const [audioActive, setAudioActive] = useState(false);

  const { completedRounds, currentSegments, clearAll, removeCurrentSegment } = useAudioCapture(audioActive);

  // Load config and models on mount
  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;
    api.getConfig().then((cfg) => {
      const app = cfg?.app as Record<string, unknown> | undefined;
      if (app?.programming_language) {
        setProgrammingLanguage(String(app.programming_language));
      }
      // config.rs places max_history_rounds under [app], not [audio] — the
      // old `cfg?.audio` read was always undefined, silently dropping the
      // user's persisted value back to the useState default on every restart.
      if (app?.max_history_rounds != null) {
        setMaxHistoryRounds(Number(app.max_history_rounds));
      }
    }).catch(() => {});
  }, []);

  const handleAudioToggle = useCallback(async () => {
    const api = window.electronAPI;
    if (!api) return;
    try {
      const result = await api.audioToggle();
      if (result.active) {
        setAudioActive(true);
        api.setStage('audio');
        showToast('语音模式已开启，开始说话...', 'accent');
      } else {
        setAudioActive(false);
        clearAll();
        api.setStage('idle');
        showToast('语音模式已关闭', 'info');
      }
    } catch (err) {
      const msg = (err as Error).message || String(err);
      console.error('[audio] Toggle failed:', msg);
      setAudioActive(false);
      api.setStage('idle');
      if (/permission|NotAllowed/i.test(msg)) {
        showToast('麦克风权限被拒绝，请在系统设置中允许', 'error');
      } else {
        showToast('语音模式启动失败', 'error');
      }
    }
  }, [showToast, clearAll]);

  const handleScreenshot = useCallback(() => window.electronAPI?.capture(), []);

  // Ref to avoid stale closure — currentSegments changes frequently
  const currentSegmentsRef = useRef(currentSegments);
  currentSegmentsRef.current = currentSegments;

  const handleSolve = useCallback(() => {
    if (audioActive) {
      // Doubao only marks utterances `definite=true` after 800 ms of silence,
      // so an `isFinal`-only gate would block solving while the user is still
      // actively speaking. Mirror InstantAnswer's stream-chat IPC: the renderer
      // owns the transcript state and submits whatever it has accumulated.
      const transcript = currentSegmentsRef.current
        .map((s) => s.text.trim())
        .filter((t) => t.length > 0)
        .join(' ');
      const hasScreenshot = appStatus.text === 'Captured' || appStatus.text === '已截图';
      if (!transcript && !hasScreenshot) {
        showToast('请先截图或说话，再按 Ctrl+Enter 解题', 'warning');
        return;
      }
      window.electronAPI?.audioSolve(transcript);
    } else {
      window.electronAPI?.solve();
    }
  }, [audioActive, appStatus.text, showToast]);

  // Ctrl+D: delete the latest final transcript segment
  const handleDeleteLastSegment = useCallback(() => {
    const segs = currentSegmentsRef.current;
    const finals = segs.filter((s) => s.isFinal && s.text.trim());
    if (finals.length > 0) {
      removeCurrentSegment(finals.length - 1);
    }
  }, [removeCurrentSegment]);

  // Screenshot streaming: listen for stream-chunk with roundNumber=-1, filtered by solveId
  const rafRef = useRef<number | null>(null);
  /** The solveId of the current active screenshot solve session (set on first chunk). */
  const activeSolveIdRef = useRef<number | null>(null);
  /** Frontend guard: true while an LLM stream is in progress. Prevents handleSolveWithReset
   *  from clearing the streaming buffer mid-stream (which would truncate the output). */
  const solvingRef = useRef(false);

  useEffect(() => {
    const api = window.electronAPI;
    if (!api) return;

    let chunkCount = 0;
    const cleanup = api.onStreamChunk(({ roundNumber, chunk, done, solveId }) => {
      if (roundNumber !== -1) return;

      chunkCount++;
      if (chunkCount === 1) {
        console.log('[App] First stream-chunk received, solveId=', solveId, 'activeSolveId=', activeSolveIdRef.current);
      }

      // On first chunk of a new solve, lock to this solveId
      if (activeSolveIdRef.current === null && solveId !== undefined) {
        activeSolveIdRef.current = solveId;
      }
      // Ignore chunks from a different (stale) solve
      if (solveId !== undefined && solveId !== activeSolveIdRef.current) {
        if (chunkCount <= 3) console.log('[App] Filtered stale chunk', solveId, '!==', activeSolveIdRef.current);
        return;
      }

      if (chunk) {
        screenshotStreamBuf.current += chunk;
        if (screenshotStreamBuf.current.length === chunk.length) {
          // First chunk — resize window (unless Settings is open) and mark solving
          solvingRef.current = true;
          if (!settingsOpenRef.current) {
            window.electronAPI?.setStage('result');
          }
        }
      }

      if (done) {
        console.log('[App] Stream DONE, total chars:', screenshotStreamBuf.current.length);
        solvingRef.current = false;
        setScreenshotStreamingText(screenshotStreamBuf.current);
        setScreenshotStreamDone(true);
        if (rafRef.current) cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      } else if (!rafRef.current) {
        rafRef.current = requestAnimationFrame(() => {
          rafRef.current = null;
          setScreenshotStreamingText(screenshotStreamBuf.current);
        });
      }
    });

    return () => {
      cleanup();
      if (rafRef.current) cancelAnimationFrame(rafRef.current);
    };
  }, []);

  // Wrap handleSolve to reset streaming state (new solve → new solveId will arrive from main)
  const handleSolveWithReset = useCallback(() => {
    // Don't reset buffer mid-stream — would truncate the output
    if (solvingRef.current) {
      showToast('正在解题中，请等待完成...', 'warning');
      return;
    }
    activeSolveIdRef.current = null;
    setScreenshotStreamingText('');
    setScreenshotStreamDone(false);
    screenshotStreamBuf.current = '';
    handleSolve();
  }, [handleSolve]);

  useIpcEvents({
    setStage, setStatus, setStatusType, setThinkingStage,
    setScreenshot, setResult,
    setProcessingTime,
    handleAudioToggle, handleSolve: handleSolveWithReset,
    handleDeleteLastSegment,
    audioActive,
    clearAudio: clearAll,
    clearStreamingText: () => {
      setScreenshotStreamingText('');
      setScreenshotStreamDone(false);
      screenshotStreamBuf.current = '';
      activeSolveIdRef.current = -1;
      solvingRef.current = false;
    },
    showToast,
    settingsOpen,
  });

  // Track whether settings is open to suppress stage changes during streaming
  const settingsOpenRef = useRef(false);

  const handleSettingsToggle = useCallback(() => {
    setSettingsOpen((prev) => {
      const next = !prev;
      settingsOpenRef.current = next;
      const api = window.electronAPI;
      if (api) {
        if (next) {
          api.setStage('settings');
          api.setIgnoreMouseEvents(false);
        } else {
          // Restore the correct stage based on current app state
          const restoreStage = audioActive ? 'audio'
            : (screenshotStreamingText ? 'result' : (STAGE_MAP[stage] || 'idle'));
          api.setStage(restoreStage);
          setTimeout(() => {
            api.setIgnoreMouseEvents(true);
            resetClickThroughState();
          }, 50);
        }
      }
      return next;
    });
  }, [stage, audioActive, screenshotStreamingText]);

  const handleToggleVisibility = useCallback(() => {
    setPanelVisible((v) => !v);
    window.electronAPI?.toggleVisibility();
  }, []);

  // Settings handlers use optimistic-update-with-rollback: the UI
  // changes immediately for responsiveness, and reverts only if the
  // backend write fails. Without the rollback, a silent IPC failure
  // would leave the UI showing one value while the LLM prompt template
  // keeps using another — exactly the silent drift class GPT5.4
  // flagged after the noop adapters were rewired.
  const handleSetProgrammingLanguage = useCallback((lang: string) => {
    const prev = programmingLanguage;
    setProgrammingLanguage(lang);
    window.electronAPI?.setCodeLanguage(lang).catch((e) => {
      console.error('[setCodeLanguage] failed, reverting UI:', e);
      setProgrammingLanguage(prev);
      showToast('设置编程语言失败', 'error');
    });
  }, [programmingLanguage, showToast]);

  const handleSetMaxHistoryRounds = useCallback((rounds: number) => {
    const clamped = Math.max(0, Math.min(10, rounds));
    const prev = maxHistoryRounds;
    setMaxHistoryRounds(clamped);
    window.electronAPI?.setMaxHistoryRounds(clamped).catch((e) => {
      console.error('[setMaxHistoryRounds] failed, reverting UI:', e);
      setMaxHistoryRounds(prev);
      showToast('设置历史轮次失败', 'error');
    });
  }, [maxHistoryRounds, showToast]);

  // Zoom state for Ctrl+8/9
  const [zoomLevel, setZoomLevel] = useState(1.0);

  // Apply zoom via CSS transform on the root element
  useEffect(() => {
    document.documentElement.style.transform = `scale(${zoomLevel})`;
    document.documentElement.style.transformOrigin = 'top center';
  }, [zoomLevel]);

  // Register Tauri global shortcuts (JS-side for reliability)
  const screenshotRef = useRef(handleScreenshot);
  const solveWithResetRef = useRef(handleSolveWithReset);
  const toggleVisRef = useRef(handleToggleVisibility);
  const audioToggleRefLocal = useRef(handleAudioToggle);
  const settingsToggleRef = useRef(handleSettingsToggle);
  const deleteLastSegRef = useRef(handleDeleteLastSegment);
  const clearAllRef = useRef(clearAll);
  const audioActiveRef = useRef(audioActive);
  screenshotRef.current = handleScreenshot;
  solveWithResetRef.current = handleSolveWithReset;
  toggleVisRef.current = handleToggleVisibility;
  audioToggleRefLocal.current = handleAudioToggle;
  settingsToggleRef.current = handleSettingsToggle;
  deleteLastSegRef.current = handleDeleteLastSegment;
  clearAllRef.current = clearAll;
  audioActiveRef.current = audioActive;

  useEffect(() => {
    registerGlobalShortcuts({
      onCapture: () => screenshotRef.current(),
      onSolve: () => solveWithResetRef.current(),
      onToggle: () => toggleVisRef.current(),
      onClear: () => {
        setStage('idle');
        setScreenshot(null);
        setResult(null);
        setAppStatus({ text: 'Ready', type: 'ready' });
        setThinkingStage('capturing');
        setProcessingTime(null);
        setScreenshotStreamingText('');
        setScreenshotStreamDone(false);
        screenshotStreamBuf.current = '';
        activeSolveIdRef.current = -1;  // sentinel: reject all stale chunks after clear
        solvingRef.current = false;
        clearAllRef.current?.();  // Clear audio panel (segments + rounds)
        // .catch on these now-real async invokes prevents an IPC failure
        // from surfacing as an unhandled promise rejection. Cost of drift
        // here is low: the UI is already cleared, and the next solve will
        // overwrite stale state.last_screenshot anyway.
        window.electronAPI?.clear().catch((e) => console.error('[clear] failed:', e));
        window.electronAPI?.setStage(audioActiveRef.current ? 'audio' : 'idle');
        showToast('已清除所有内容', 'info');
      },
      onAudioToggle: () => audioToggleRefLocal.current(),
      onQuit: () => window.electronAPI?.quit(),
      onToggleTheme: () => document.documentElement.classList.toggle('light'),
      onMoveWindow: (dx, dy) => window.electronAPI?.moveWindow(dx, dy),
      onScroll: (dir) => {
        const panel = document.querySelector('.settings-panel')
          || document.querySelector('.result-panel')
          || document.querySelector('.audio-panel');
        if (panel) {
          panel.scrollBy({ top: dir === 'up' ? -80 : 80, behavior: 'instant' as ScrollBehavior });
        }
      },
      onDeleteLastSegment: () => deleteLastSegRef.current(),
      onOpacityDown: () => {
        window.electronAPI?.adjustOpacity(-0.1).catch((e) =>
          console.error('[adjustOpacity -0.1] failed:', e),
        );
      },
      onOpacityUp: () => {
        window.electronAPI?.adjustOpacity(0.1).catch((e) =>
          console.error('[adjustOpacity +0.1] failed:', e),
        );
      },
      onZoomOut: () => setZoomLevel((z) => Math.max(0.5, +(z - 0.1).toFixed(1))),
      onZoomIn: () => setZoomLevel((z) => Math.min(2.0, +(z + 0.1).toFixed(1))),
      onToggleDeepThinking: () => setDeepThinking((prev) => {
        const next = !prev;
        console.log(`[deep-thinking] ${next ? 'ON' : 'OFF'}`);
        // Optimistic toggle: UI reflects `next` immediately. If the
        // backend setHints invoke fails, revert to `prev` so the
        // indicator doesn't lie about what the LLM will see in the
        // next solve. Same drift-prevention pattern as the Settings
        // handlers above.
        window.electronAPI?.setHints(next ? 'deep_thinking: enabled' : '').catch((e) => {
          console.error('[setHints] failed, reverting deep-thinking:', e);
          setDeepThinking(prev);
          showToast('切换 Deep Thinking 失败', 'error');
        });
        return next;
      }),
      onSaveScreenshot: () => {
        window.electronAPI?.saveScreenshot()
          .then((path: string) => showToast(`截图已保存: ${path}`, 'info'))
          .catch((e: unknown) => showToast(`保存截图失败: ${(e as Error)?.message || e}`, 'error'));
      },
    }).then(report => {
      if (report.failed.length > 0) {
        const detail = report.failed.map(f => f.shortcut).join(', ');
        console.error(`[App] ${report.failed.length}/${report.total} shortcuts failed:`, report.failed);
        showToast(`快捷键 ${report.failed.length}/${report.total} 注册失败: ${detail}`, 'warning');
      } else {
        console.log(`[App] all ${report.total} shortcuts registered (platform=${report.platformDetected})`);
      }
    }).catch(e => {
      console.error('[App] registerGlobalShortcuts threw:', e);
      showToast('快捷键注册全部失败：' + ((e as Error)?.message || String(e)), 'error');
    });
  }, []);

  const displayStatus = STATUS_ZH[appStatus.text] || appStatus.text;
  const showAudioPanel = panelVisible && audioActive;

  return (
    <ErrorBoundary>
    <div className="app-shell">
      <TopBar
        status={displayStatus}
        statusType={appStatus.type}
        visible={panelVisible}
        audioActive={audioActive}
        toast={toast}
        onScreenshot={handleScreenshot}
        onSolve={handleSolveWithReset}
        onToggleVisibility={handleToggleVisibility}
        onAudioToggle={handleAudioToggle}
        onSettingsToggle={handleSettingsToggle}
      />

      {settingsOpen && (
        <SettingsPanel
          programmingLanguage={programmingLanguage}
          maxHistoryRounds={maxHistoryRounds}
          onSetProgrammingLanguage={handleSetProgrammingLanguage}
          onSetMaxHistoryRounds={handleSetMaxHistoryRounds}
          onClose={handleSettingsToggle}
        />
      )}

      {showAudioPanel && !settingsOpen && (
        <AudioPanel
          completedRounds={completedRounds}
          currentSegments={currentSegments}
          isCapturing={audioActive}
          isThinking={stage === 'thinking'}
          onRemoveSegment={removeCurrentSegment}
        />
      )}

      {!audioActive && !settingsOpen && panelVisible && (stage === 'captured' || (stage === 'thinking' && !screenshotStreamingText)) && (
        <ThinkingPanel
          screenshot={screenshot}
          thinking={stage === 'thinking'}
          thinkingStage={thinkingStage}
        />
      )}
      {!audioActive && !settingsOpen && panelVisible && screenshotStreamingText && (
        <ResultPanel
          streamingText={screenshotStreamingText}
          streamDone={screenshotStreamDone}
          processingTime={processingTime}
        />
      )}
      {!audioActive && !settingsOpen && panelVisible && stage === 'complete' && result && !screenshotStreamingText && (
        <ResultPanel
          result={result}
          processingTime={processingTime}
        />
      )}
    </div>
    </ErrorBoundary>
  );
}
