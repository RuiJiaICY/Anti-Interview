import { useRef, useEffect } from 'react';
import { invoke, Channel } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

/**
 * Tauri version of MouseEventTracker.
 * Uses Rust-side cursor polling via Channel (no `forward` option in Tauri).
 *
 * IMPORTANT: A single global cursor stream is shared across ALL MouseEventTracker
 * instances. The stream starts when the first instance mounts and stops when the
 * last instance unmounts. This prevents the "double cursor thread" bug where
 * multiple components (TopBar, ThinkingPanel, ResultPanel, etc.) each spawned
 * their own polling thread.
 */

interface CursorEvent {
  x: number;
  y: number;
  win_x: number;
  win_y: number;
}

const INTERACTIVE_SELECTOR =
  'button, a[href], input, select, textarea, [role="button"], .clickable';

// ── macOS hitTest rect sync ────────────────────────────────────────────────
// Collects bounding rects of all interactive elements and sends to Rust.
// Rust's hitTest: override uses these to decide click-through vs handle.

/** Sync all interactive element rects to Rust for macOS hitTest: override. */
export function syncInteractiveRects(): void {
  const els = document.querySelectorAll(INTERACTIVE_SELECTOR);
  const rects: [number, number, number, number][] = [];
  els.forEach(el => {
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) {
      rects.push([r.left, r.top, r.width, r.height]);
    }
  });
  invoke('sync_interactive_rects', { rects }).catch(() => {});
}

let rectSyncTimer: ReturnType<typeof setInterval> | null = null;

function startRectSync(): void {
  if (rectSyncTimer) return;
  syncInteractiveRects(); // immediate first sync
  rectSyncTimer = setInterval(syncInteractiveRects, 200);
}

function stopRectSync(): void {
  if (rectSyncTimer) {
    clearInterval(rectSyncTimer);
    rectSyncTimer = null;
  }
}

let lastIgnoreValue: boolean | null = null;
let needsRefresh = false;

function setIgnore(ignore: boolean): void {
  if (ignore === lastIgnoreValue) return;
  lastIgnoreValue = ignore;
  invoke('set_ignore_cursor', { ignore }).catch((e) =>
    console.error('[MouseEventTracker] set_ignore_cursor failed:', e)
  );
}

/**
 * Reset the cached ignore state so the next cursor poll will re-send the command.
 * Call this after any external code changes click-through state (e.g. Settings toggle).
 */
export function resetClickThroughState(): void {
  lastIgnoreValue = null;
  needsRefresh = true;
}

// ── Global singleton cursor stream ──────────────────────────────────────────

type CursorCallback = (ev: CursorEvent) => void;

/** Ref count of mounted MouseEventTracker instances. */
let instanceCount = 0;
/** Set of per-instance cursor callbacks. */
const listeners = new Set<CursorCallback>();
/** Cleanup function for the reset-click-through event listener. */
let unlistenResetGlobal: (() => void) | null = null;
/** Promise for the in-flight listen() call, used to unlisten even if the promise hasn't resolved yet. */
let resetListenPromise: Promise<() => void> | null = null;

function startGlobalStream(): void {
  if (instanceCount > 1) {
    // Stream already running from a previous mount
    return;
  }
  console.log('[MouseEventTracker] Starting GLOBAL cursor stream (instances=1)');

  // Start periodic rect sync for macOS hitTest: override
  startRectSync();

  const channel = new Channel<CursorEvent>();
  let msgCount = 0;

  channel.onmessage = (ev: CursorEvent) => {
    msgCount++;
    if (msgCount === 1) {
      console.log('[MouseEventTracker] First cursor event:', ev);
    }
    // Fan out to all registered listeners
    for (const cb of listeners) {
      cb(ev);
    }
  };

  invoke('start_cursor_stream', { channel })
    .then(() => console.log('[MouseEventTracker] Global cursor stream started OK'))
    .catch((e) => console.error('[MouseEventTracker] start_cursor_stream FAILED:', e));

  // Global reset listener (one only).
  // Unlisten any existing listener first to prevent leaks on StrictMode double-mount
  // (the previous listen() promise may not have resolved before stopGlobalStream ran).
  if (unlistenResetGlobal) {
    unlistenResetGlobal();
    unlistenResetGlobal = null;
  }
  resetListenPromise = listen('reset-click-through', () => {
    console.log('[MouseEventTracker] Reset click-through state');
    lastIgnoreValue = null;
  });
  resetListenPromise.then((fn) => {
    unlistenResetGlobal = fn;
  });
}

function stopGlobalStream(): void {
  if (instanceCount > 0) {
    // Other instances still mounted
    return;
  }
  console.log('[MouseEventTracker] Stopping GLOBAL cursor stream (instances=0)');
  stopRectSync();
  invoke('stop_cursor_stream').catch(() => {});
  if (unlistenResetGlobal) {
    unlistenResetGlobal();
    unlistenResetGlobal = null;
  } else if (resetListenPromise) {
    // listen() promise hasn't resolved yet — unlisten when it does
    resetListenPromise.then((fn) => fn()).catch(() => {});
  }
  resetListenPromise = null;
}

// ── Component ───────────────────────────────────────────────────────────────

export function MouseEventTracker({ children }: { children: React.ReactNode }) {
  const containerRef = useRef<HTMLDivElement>(null);
  const onInteractiveRef = useRef(false);
  /** Prevent cursor polling from re-enabling click-through during a click */
  const clickLockRef = useRef(false);

  useEffect(() => {
    // Register this instance
    instanceCount++;

    const handler: CursorCallback = (ev) => {
      const dpr = window.devicePixelRatio || 1;
      const clientX = (ev.x - ev.win_x) / dpr;
      const clientY = (ev.y - ev.win_y) / dpr;

      const container = containerRef.current;
      if (!container) return;

      if (needsRefresh) {
        needsRefresh = false;
        onInteractiveRef.current = false;
        clickLockRef.current = false;
      }

      const rect = container.getBoundingClientRect();
      const inContainer =
        clientX >= rect.left &&
        clientX <= rect.right &&
        clientY >= rect.top &&
        clientY <= rect.bottom;

      if (!inContainer) {
        if (onInteractiveRef.current && !clickLockRef.current) {
          onInteractiveRef.current = false;
          setIgnore(true);
        }
        return;
      }

      // Don't toggle during click lock — prevents click from passing through
      if (clickLockRef.current) return;

      const hit = document.elementFromPoint(clientX, clientY);
      const isInteractive = hit?.closest(INTERACTIVE_SELECTOR) != null;

      if (isInteractive && !onInteractiveRef.current) {
        onInteractiveRef.current = true;
        setIgnore(false);
      } else if (!isInteractive && onInteractiveRef.current && !clickLockRef.current) {
        onInteractiveRef.current = false;
        setIgnore(true);
      }
    };

    listeners.add(handler);
    startGlobalStream();

    // Prevent click-through during button clicks.
    // When user presses mouse on an interactive element, lock click-through OFF
    // for 200ms so the full click (down+up) stays in our window.
    const handlePointerDown = (e: PointerEvent) => {
      const target = e.target as HTMLElement;
      if (target?.closest(INTERACTIVE_SELECTOR)) {
        e.stopPropagation();
        clickLockRef.current = true;
        setIgnore(false); // Ensure window is solid
        // Release lock after click completes
        setTimeout(() => { clickLockRef.current = false; }, 200);
      }
    };

    // Note: mousedown preventDefault() was removed — it blocked click events on
    // macOS when ignoresMouseEvents was dynamically toggled. The _setPreventsActivation
    // WindowServer tag now handles focus-steal prevention at a lower level.

    const container = containerRef.current;
    container?.addEventListener('pointerdown', handlePointerDown, true);

    return () => {
      container?.removeEventListener('pointerdown', handlePointerDown, true);
      listeners.delete(handler);
      instanceCount--;

      if (onInteractiveRef.current) {
        onInteractiveRef.current = false;
        setIgnore(true);
      }

      stopGlobalStream();
    };
  }, []);

  return <div ref={containerRef}>{children}</div>;
}
