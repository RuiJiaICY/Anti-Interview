//! Read-only snapshots the harness driver pulls over IPC.
//!
//! Two snapshot kinds:
//! - `StateSnapshot`: backend-state view of `InnerState` plus solving/cancel
//!   atomics, suitable for asserting "stage moved to Thinking" or
//!   "audio_rounds count grew to N" without exposing full screenshot bytes.
//! - `WindowSnapshot`: platform-specific window probes — Windows reads
//!   GWL_EXSTYLE bits via GetWindowLongPtrW, macOS reads REAL_PANEL_PTR and
//!   panel level / collectionBehavior via msg_send.

use serde::{Deserialize, Serialize};

use crate::state::AppStage;

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
pub struct StateSnapshot {
    pub stage: AppStage,
    pub audio_active: bool,
    pub visible: bool,
    pub opacity: f64,
    pub hints: String,
    pub code_language: String,
    pub max_history_rounds: usize,
    pub last_screenshot_size: usize,
    pub audio_rounds_count: usize,
    pub round_counter: usize,
    pub solve_counter: u64,
    pub solving_flag: bool,
    pub cancel_flag: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
pub struct WindowSnapshot {
    /// Logical width / height as Tauri reports them.
    pub logical_width: u32,
    pub logical_height: u32,
    /// Outer position (Tauri PhysicalPosition).
    pub outer_x: i32,
    pub outer_y: i32,
    /// Windows: GWL_EXSTYLE bitmask. macOS: 0.
    pub win_ex_style: i64,
    /// Windows: SetWindowDisplayAffinity probe — true if WDA_EXCLUDEFROMCAPTURE bit set.
    pub display_affinity_excluded: bool,
    /// Windows: WS_EX_TOPMOST bit currently set on GWL_EXSTYLE. Mirrors the
    /// `apply_win32_stealth` post-condition (SetWindowPos with HWND_TOPMOST).
    /// Lets tests assert "stealth bits applied" without parsing the bitmask.
    pub is_topmost: bool,
    /// macOS: REAL_PANEL_PTR != 0 — proves the genuine NSPanel reparent ran.
    pub mac_real_panel_alive: bool,
    /// macOS: panel level (NSScreenSaverWindowLevel == 1000 expected).
    pub mac_panel_level: i64,
    /// macOS: raw NSWindowCollectionBehavior bitmask from
    /// `[panel collectionBehavior]`. Fullscreen-overlay parity requires the
    /// FullScreenAuxiliary bit (0x100); CanJoinAllSpaces is 0x1; Stationary
    /// is 0x10. Tests AND this with the bit they care about.
    pub mac_panel_collection_behavior: u64,
    /// macOS: result of `[panel isVisible]`. False after `orderOut:` or when
    /// the panel was never made visible.
    pub mac_panel_visible: bool,
    /// Window stealth atomics (set by apply_win32_stealth + set_focusable).
    pub focusable: bool,
    pub ignore_cursor: bool,
    pub window_alpha: u8,
}
