//! Contract tests for which Rust commands may / must emit `stage-changed`.
//!
//! Two rules:
//!   1. `commands::set_stage` MUST NOT emit `stage-changed`. The frontend
//!      invokes it solely to resize the overlay, and an echo would let
//!      onStateChange cascade `captured -> thinking` with no actual solve in
//!      flight, leaving the UI perpetually "thinking".
//!   2. `llm::client::run_solve_stream` MUST emit `stage-changed: Complete`
//!      after a successful stream (cancel-aware) so the frontend can leave
//!      the thinking stage. Without it the UI stays "thinking" even after
//!      the result has fully streamed in.
//!
//! Both rules mirror InstantAnswer's behavior — see its set_stage
//! (no emit) and its post-stream `state-change "complete"` emit.

#![cfg(feature = "shared")]

const COMMANDS_RS: &str = include_str!("../../src/commands.rs");
const LLM_CLIENT_RS: &str = include_str!("../../src/llm/client.rs");

/// Slice the body of a top-level fn from `pub async fn <name>(` to the next
/// `#[tauri::command]` (or end of file).
fn fn_body<'a>(src: &'a str, marker: &str) -> &'a str {
    let start = src
        .find(marker)
        .unwrap_or_else(|| panic!("function not found: {}", marker));
    let after = start + marker.len();
    let end = src[after..]
        .find("\n#[tauri::command]")
        .map(|i| after + i)
        .unwrap_or(src.len());
    &src[start..end]
}

#[test]
fn set_stage_does_not_emit_stage_changed() {
    let body = fn_body(COMMANDS_RS, "pub async fn set_stage(");
    assert!(
        !body.contains("emit(\"stage-changed\""),
        "set_stage must not emit \"stage-changed\". The frontend calls \
         api.setStage() to resize the window; if the backend echoes back, \
         onStateChange cascades captured -> thinking with no solve in flight \
         and the UI is stuck in thinking forever. See InstantAnswer's \
         set_stage for the same contract.\n\nbody was:\n{}",
        body
    );
}

#[test]
fn set_stage_still_resizes_window() {
    let body = fn_body(COMMANDS_RS, "pub async fn set_stage(");
    assert!(
        body.contains("set_size("),
        "set_stage must still call set_size — the frontend depends on \
         this command to grow/shrink the overlay. Body was:\n{}",
        body
    );
}

#[test]
fn set_stage_uses_logical_size_not_physical() {
    let body = fn_body(COMMANDS_RS, "pub async fn set_stage(");
    assert!(
        body.contains("LogicalSize"),
        "set_stage must pass LogicalSize so Tauri scales the height by \
         the monitor's DPI factor. PhysicalSize bypasses DPI scaling and \
         clips the React panel on high-DPI displays — matches InstantAnswer's \
         set_stage. body was:\n{}",
        body
    );
    assert!(
        !body.contains("PhysicalSize"),
        "set_stage must not use PhysicalSize for set_size. body was:\n{}",
        body
    );
}

#[test]
fn capture_still_emits_stage_changed() {
    let body = fn_body(COMMANDS_RS, "pub async fn capture(");
    assert!(
        body.contains("emit(\"stage-changed\""),
        "capture must still emit stage-changed (Captured) so the UI \
         can react to a real screenshot. Body was:\n{}",
        body
    );
}

#[test]
fn run_solve_stream_emits_complete_on_success() {
    // run_solve_stream is `pub async fn`, not a tauri::command, so it isn't
    // bounded by `#[tauri::command]`. Slice from its declaration to the
    // closing `}` at column 0 that ends the fn.
    let marker = "pub async fn run_solve_stream(";
    let start = LLM_CLIENT_RS
        .find(marker)
        .expect("run_solve_stream not found in client.rs");
    let body = &LLM_CLIENT_RS[start..];
    // Trim to the first "\n}\n" (top-level closing brace) — first match suffices
    // because no nested fn_body exists inside run_solve_stream.
    let body_end = body
        .find("\n}\n")
        .map(|i| i + 3)
        .unwrap_or(body.len());
    let body = &body[..body_end];

    assert!(
        body.contains("emit(\"stage-changed\""),
        "run_solve_stream must emit stage-changed on the success path so \
         the React UI can leave 'thinking' once streaming completes. \
         Without it the spinner stays on forever even after the result \
         has rendered.\n\nbody was:\n{}",
        body
    );
    assert!(
        body.contains("AppStage::Complete"),
        "the emit must specifically transition to AppStage::Complete (\"complete\"). \
         body was:\n{}",
        body
    );
    // Cancel-aware: the emit must be guarded by a cancel check so cancelled
    // solves don't bounce to Complete.
    assert!(
        body.contains("cancel.load("),
        "the Complete emit must be cancel-aware — cancelled solves should \
         not transition to Complete. body was:\n{}",
        body
    );
}
