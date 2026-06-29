import { invoke as rawInvoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ElectronAPI, TranscriptSegment } from "../types";

function invoke(cmd: string, args?: Record<string, unknown>): Promise<any> {
  return rawInvoke(cmd, args).catch((e) => {
    console.error(`[tauri-adapter] invoke('${cmd}') failed:`, e);
    throw e;
  });
}

function invokeVoid(cmd: string, args?: Record<string, unknown>): void {
  rawInvoke(cmd, args).catch((e) => {
    console.error(`[tauri-adapter] invokeVoid('${cmd}') failed:`, e);
  });
}

function onEvent<T>(event: string, callback: (data: T) => void): () => void {
  let unlisten: UnlistenFn | null = null;
  let cancelled = false;

  listen<T>(event, (e) => {
    callback(e.payload);
  }).then((fn) => {
    if (cancelled) {
      fn();
    } else {
      unlisten = fn;
    }
  });

  return () => {
    cancelled = true;
    if (unlisten) unlisten();
  };
}

export function createTauriAdapter(): ElectronAPI {
  return {
    setStage: (stage) => {
      invokeVoid("set_stage", { stage });
      import('../components/MouseEventTracker').then(m => m.syncInteractiveRects()).catch(() => {});
    },
    setClickThrough: (enabled) => { invokeVoid("set_ignore_cursor", { ignore: enabled }); },
    setFocusable: (focusable) => { invokeVoid("set_focusable", { focusable }); },
    setIgnoreMouseEvents: (ignore) => { invokeVoid("set_ignore_cursor", { ignore }); },
    setOpacity: (value) => {
      const alpha = Math.max(0, Math.min(255, Math.round(value * 255)));
      invokeVoid("set_opacity", { alpha });
    },
    adjustOpacity: (delta) => invoke("adjust_opacity", { delta }),
    moveWindow: (dx, dy) => { invokeVoid("move_window", { dx, dy }); },
    toggleVisibility: () => { invokeVoid("toggle_visibility"); },
    quit: () => { invokeVoid("quit_app"); },

    capture: () => invoke("capture"),
    solve: () => invoke("solve"),
    setHints: (hints) => invoke("set_hints", { hints }),
    setCodeLanguage: (language) => invoke("set_code_language", { language }),
    getConfig: () => invoke("get_config"),
    clear: () => invoke("clear"),
    saveScreenshot: () => invoke("save_screenshot"),
    shutdown: () => invoke("quit_app"),

    audioToggle: () => invoke("audio_toggle"),
    audioSolve: (transcript) => invoke("audio_solve", { transcript }),
    sendTranscriptSegment: (_segment) => { /* AntiInterview backend handles transcripts internally */ },
    sendAudioChunk: (pcmData) => { invokeVoid("audio_chunk", { pcmData }); },
    setMaxHistoryRounds: (rounds) => invoke("set_max_history_rounds", { rounds }),

    onHotkey: (cb) => onEvent<string>("hotkey", cb),
    // Backend emits `stage-changed` with AppStage enum (lowercase string).
    onStateChange: (cb) => onEvent<string>("stage-changed", (state) => cb({ state })),
    // Backend emits `screenshot-captured` with { imageB64 } (camelCase).
    onScreenshot: (cb) => onEvent<{ imageB64: string }>("screenshot-captured", (p) => cb({ image_b64: p.imageB64 })),
    onError: (cb) => onEvent<{ code?: string; message: string }>("error", (p) => cb({ message: p.message })),
    onStatus: (cb) => onEvent<string>("status", (text) => cb({ text })),
    onConfig: (cb) => onEvent<Record<string, unknown>>("config", cb),
    onAudioStatus: (cb) => onEvent<string>("audio-status", (state) => cb({ state })),
    onTranscriptUpdate: (cb) => onEvent<TranscriptSegment>("transcript-update", cb),
    onRoundCommitted: (cb) => onEvent<{ roundNumber: number }>("round-committed", cb),
    onStreamChunk: (cb) => onEvent<{ roundNumber: number; chunk: string; done: boolean; solveId?: number }>("stream-chunk", cb),
  };
}
