//! In-process event recorder for harness assertions.
//!
//! Production code emits `stage-changed`, `screenshot-captured`,
//! `stream-chunk`, `stream-done`, `round-committed`, `transcript-update`,
//! `error` via `window.emit(...)` (and a few `app.emit(...)`). The harness
//! needs to assert ordering invariants on those events (e.g. "round-committed
//! must arrive strictly before the first stream-chunk of that round").
//!
//! Implementation: at app setup we register a `tauri::Listener::listen`
//! handler for each event name. Each handler appends to a process-wide
//! ring buffer along with a monotonically-increasing sequence number and an
//! epoch-ms wall-clock timestamp. The buffer caps at MAX_EVENTS so a long
//! solve doesn't OOM the test process; oldest entries roll off.
//!
//! Read via `e2e_get_event_log()`; clear via `e2e_clear_event_log()` or
//! `e2e_reset_runtime_state()` (which clears alongside other state).

use once_cell::sync::Lazy;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::Listener;

/// Events the harness records. Keep this list aligned with the actual
/// `emit(...)` call sites in commands.rs + llm/client.rs.
const EVENT_NAMES: &[&str] = &[
    "stage-changed",
    "screenshot-captured",
    "stream-chunk",
    "stream-done",
    "round-committed",
    "transcript-update",
    "error",
];

const MAX_EVENTS: usize = 4096;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct EventEntry {
    /// Event name (matches the strings above).
    pub name: String,
    /// JSON-encoded payload (Tauri delivers payloads as a serialized string
    /// from the listener side; for typed assertions parse JSON test-side).
    pub payload_json: String,
    /// Monotonically increasing sequence — use this for ordering, not the
    /// timestamp (which can repeat on fast emits).
    pub seq: u64,
    /// Wall-clock epoch milliseconds at the moment the listener fired.
    pub epoch_ms: u64,
}

static EVENT_LOG: Lazy<Mutex<VecDeque<EventEntry>>> =
    Lazy::new(|| Mutex::new(VecDeque::new()));
static SEQ: AtomicU64 = AtomicU64::new(0);

/// Hook every event name we care about. Called once from `lib.rs::run`
/// during `.setup(...)` when `--features e2e-harness` is on.
pub fn install_listeners(app: &tauri::AppHandle) {
    for &name in EVENT_NAMES {
        let owned_name = name.to_string();
        app.listen(name, move |evt| {
            let payload_json = evt.payload().to_string();
            let epoch_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let seq = SEQ.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut log) = EVENT_LOG.lock() {
                log.push_back(EventEntry {
                    name: owned_name.clone(),
                    payload_json,
                    seq,
                    epoch_ms,
                });
                while log.len() > MAX_EVENTS {
                    log.pop_front();
                }
            }
        });
    }
}

/// Snapshot the buffer. Returns a clone so the test can iterate at leisure
/// without holding the lock.
pub fn read_log() -> Vec<EventEntry> {
    EVENT_LOG
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

/// Drop every recorded event.
pub fn clear_log() {
    if let Ok(mut g) = EVENT_LOG.lock() {
        g.clear();
    }
}
