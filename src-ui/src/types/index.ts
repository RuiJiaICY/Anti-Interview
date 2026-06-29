export type AppStage = 'idle' | 'captured' | 'thinking' | 'complete';

// These types are mirrored in electron/shared-types.ts — keep in sync.
/** 3-section result matching the LLM response format. */
export interface StructuredResult {
  analysis: string;
  solution: string;
  key_points: string;
}

/** Transcript segment from audio capture. */
export interface TranscriptSegment {
  speaker: 'user';
  text: string;
  timestamp: number;
  isFinal: boolean;
}

/** A completed conversation round: transcript segments + LLM response. */
export interface AudioRound {
  roundNumber: number;
  segments: TranscriptSegment[];
  llmResult: StructuredResult | null;
  resultMeta: { provider: string; model: string; time: number | null } | null;
  /** Raw streaming markdown text (accumulated during streaming, final after completion). */
  streamingText: string;
}

export interface ElectronAPI {
  // Window controls
  setStage: (stage: string) => void;
  setClickThrough: (enabled: boolean) => void;
  setFocusable: (focusable: boolean) => void;
  setIgnoreMouseEvents: (ignore: boolean) => void;
  setOpacity: (value: number) => void;
  adjustOpacity: (delta: number) => Promise<number>;
  moveWindow: (dx: number, dy: number) => void;
  toggleVisibility: () => void;
  quit: () => void;

  // Backend commands
  capture: () => Promise<void>;
  solve: () => Promise<void>;
  setHints: (hints: string) => Promise<void>;
  setCodeLanguage: (language: string) => Promise<void>;
  getConfig: () => Promise<Record<string, unknown>>;
  clear: () => Promise<void>;
  saveScreenshot: () => Promise<string>;
  shutdown: () => Promise<void>;

  // Audio commands
  audioToggle: () => Promise<{ active: boolean }>;
  audioSolve: (transcript: string) => Promise<void>;
  sendTranscriptSegment: (segment: TranscriptSegment) => void;
  sendAudioChunk: (pcmData: number[]) => void;
  setMaxHistoryRounds: (rounds: number) => Promise<void>;

  // Events from main process — each returns a cleanup function to remove the listener
  onHotkey: (callback: (action: string) => void) => () => void;
  onStateChange: (callback: (data: { state: string }) => void) => () => void;
  onScreenshot: (callback: (data: { image_b64: string }) => void) => () => void;
  onError: (callback: (data: { message: string }) => void) => () => void;
  onStatus: (callback: (data: { text: string }) => void) => () => void;
  onConfig: (callback: (data: Record<string, unknown>) => void) => () => void;

  // Audio events
  onAudioStatus: (callback: (data: { state: string }) => void) => () => void;
  onTranscriptUpdate: (callback: (data: TranscriptSegment) => void) => () => void;
  onRoundCommitted: (callback: (data: { roundNumber: number }) => void) => () => void;
  onStreamChunk: (callback: (data: { roundNumber: number; chunk: string; done: boolean; solveId?: number }) => void) => () => void;
}

declare global {
  interface Window {
    electronAPI: ElectronAPI;
  }
}
