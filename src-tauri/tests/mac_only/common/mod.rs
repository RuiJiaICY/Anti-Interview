//! Shared harness helpers for `tests/mac_only/test_e2e_macos_*.rs`.
//!
//! macOS WKWebView lacks Chrome DevTools Protocol so we can't drive the
//! Tauri IPC the way the Windows Playwright harness does. Instead these
//! Mac tests work by:
//!
//!   1. Writing an optional ANTI_INTERVIEW_E2E_BOOTSTRAP JSON spec to a
//!      tempfile (mock LLM/ASR scripts the binary should install at setup).
//!   2. Spawning `target/debug/anti-interview` with that env var pointing at
//!      the spec file. Stderr is piped so the test can wait for canonical
//!      log markers.
//!   3. Optionally triggering global hotkeys via AppleScript (`osascript`)
//!      since `CGEventPost` from a non-trusted process is blocked under
//!      modern macOS.
//!   4. Scanning stderr for the marker(s) the system under test should emit.
//!   5. Sending SIGTERM and reaping the child.
//!
//! These tests REQUIRE running on macOS with:
//!   - `--features e2e-harness` baked into the binary
//!   - Accessibility permission for the parent terminal (so AppleScript can
//!     synthesize key events)
//!   - Screen Recording permission (only for #7 capture-chain test)
//!   - Microphone permission (only for #8 audio-chain test if NOT mocked)
//!
//! All four constraints are one-time setup. On first run macOS shows the
//! usual TCC prompt; subsequent test runs are silent.

#![cfg(all(feature = "e2e-harness", target_os = "macos"))]
// Each consumer brings these into scope, so any local `dead_code` chatter
// when a single test file uses only a subset is harmless.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Default port-and-paths the tests reuse.
pub const BOOTSTRAP_ENV_VAR: &str = "ANTI_INTERVIEW_E2E_BOOTSTRAP";

/// Path to the harness-enabled binary. Built fresh by `cargo build --features
/// e2e-harness` (cargo test rebuilds the bin target automatically too).
pub fn binary_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
        .join("debug")
        .join("anti-interview")
}

/// Build the harness bootstrap JSON spec file. Returns the path so it can be
/// passed to `spawn_binary(..., Some(path))`. Caller may drop the temp_dir
/// (held in MacHarness) to clean up.
pub fn write_bootstrap_spec(
    temp_dir: &std::path::Path,
    spec_json: &str,
) -> std::io::Result<PathBuf> {
    let p = temp_dir.join("bootstrap.json");
    std::fs::write(&p, spec_json)?;
    Ok(p)
}

/// Running anti-interview instance + a background stderr reader.
pub struct MacHarness {
    pub child: Child,
    pub stderr: Arc<Mutex<Vec<String>>>,
    /// Tempdir holding bootstrap.json + config snapshot. Auto-cleaned on drop.
    pub tempdir: tempfile::TempDir,
    /// Receives every stderr line the moment it lands — useful for
    /// `wait_for_marker` polling without re-scanning the whole buffer.
    pub stderr_rx: mpsc::Receiver<String>,
    config_backup: Option<PathBuf>,
    config_target: PathBuf,
    /// Vite dev server we spawned (None if one was already running on :5174).
    vite_child: Option<Child>,
}

const VITE_PORT: u16 = 5174;

/// Probe `127.0.0.1:VITE_PORT` for a live HTTP server. Returns true within
/// the timeout. Used both to skip spawning Vite when the user is already
/// running it, and to wait for our spawn to come up.
fn vite_is_up(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{}", VITE_PORT).parse().unwrap(),
            Duration::from_millis(200),
        )
        .is_ok()
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

impl MacHarness {
    /// Spawn the binary. If `bootstrap_spec` is Some, writes it to a tempfile
    /// and sets ANTI_INTERVIEW_E2E_BOOTSTRAP for the child.
    pub fn spawn(bootstrap_spec: Option<&str>) -> std::io::Result<Self> {
        let tempdir = tempfile::tempdir()?;

        // Manage the user's `_local/config.toml` the same way the Playwright
        // harness does on Windows: back it up, write a deterministic test
        // config, restore on drop.
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let config_target = repo_root.join("_local").join("config.toml");
        if let Some(parent) = config_target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let config_backup = if config_target.exists() {
            let p = tempdir.path().join("config.toml.bak");
            std::fs::copy(&config_target, &p)?;
            Some(p)
        } else {
            None
        };
        std::fs::write(&config_target, default_test_config_toml())?;

        let bootstrap_path = match bootstrap_spec {
            Some(json) => Some(write_bootstrap_spec(tempdir.path(), json)?),
            None => None,
        };

        // Debug builds load the React app from devUrl=http://127.0.0.1:5174.
        // Without Vite running, WKWebView shows a blank page, the React app
        // never mounts, registerGlobalShortcuts() never runs, and Option+*
        // hotkeys go nowhere. Detect-or-spawn Vite before the binary.
        let mut vite_child: Option<Child> = None;
        if !vite_is_up(Duration::from_millis(400)) {
            let src_ui = repo_root.join("src-ui");
            if !src_ui.join("package.json").exists() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "src-ui/package.json missing at {} — sync the full repo before running mac e2e",
                        src_ui.display()
                    ),
                ));
            }
            eprintln!("[harness] Vite not detected on :{}; spawning `npm run dev`...", VITE_PORT);
            let child = Command::new("npm")
                .args(["run", "dev"])
                .current_dir(&src_ui)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .stdin(Stdio::null())
                .spawn()
                .map_err(|e| std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!(
                        "failed to spawn `npm run dev` in {}: {}. \
                         Install deps first (`cd src-ui && npm install`).",
                        src_ui.display(), e
                    ),
                ))?;
            vite_child = Some(child);

            if !vite_is_up(Duration::from_secs(25)) {
                if let Some(mut c) = vite_child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "Vite did not come up on :{} within 25 s. \
                         Try `cd src-ui && npm install && npm run dev` manually to see the real error.",
                        VITE_PORT
                    ),
                ));
            }
            eprintln!("[harness] Vite ready on :{}", VITE_PORT);
        } else {
            eprintln!("[harness] reusing existing Vite on :{}", VITE_PORT);
        }

        let bin = binary_path();
        if !bin.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "binary not found at {} — run `cargo build --features e2e-harness` first",
                    bin.display()
                ),
            ));
        }

        let mut cmd = Command::new(&bin);
        cmd.stderr(Stdio::piped()).stdout(Stdio::piped());
        if let Some(p) = &bootstrap_path {
            cmd.env(BOOTSTRAP_ENV_VAR, p);
        }
        let mut child = cmd.spawn()?;

        let stderr_buf = Arc::new(Mutex::new(Vec::<String>::new()));
        let (tx, rx) = mpsc::channel::<String>();
        if let Some(err) = child.stderr.take() {
            let buf = Arc::clone(&stderr_buf);
            let tx2 = tx.clone();
            thread::spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().flatten() {
                    // Mirror to local stdout for live debugging; cheap.
                    eprintln!("[binary] {}", line);
                    {
                        let mut g = buf.lock().unwrap();
                        g.push(line.clone());
                    }
                    let _ = tx2.send(line);
                }
            });
        }
        // Drain stdout too so the pipe doesn't fill and block the child.
        if let Some(out) = child.stdout.take() {
            thread::spawn(move || {
                let reader = BufReader::new(out);
                for _line in reader.lines().flatten() {}
            });
        }

        Ok(MacHarness {
            child,
            stderr: stderr_buf,
            tempdir,
            stderr_rx: rx,
            config_backup,
            config_target,
            vite_child,
        })
    }

    /// Wait until any stderr line so far contains `needle`. Returns Ok if
    /// found within `timeout`, Err on timeout.
    pub fn wait_for_marker(&self, needle: &str, timeout: Duration) -> Result<(), String> {
        // Check existing buffer first to avoid races.
        {
            let g = self.stderr.lock().unwrap();
            if g.iter().any(|l| l.contains(needle)) {
                return Ok(());
            }
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.stderr_rx.recv_timeout(remaining.min(Duration::from_millis(250))) {
                Ok(line) => {
                    if line.contains(needle) {
                        return Ok(());
                    }
                }
                Err(_) => {
                    // Re-check buffer in case the line landed while we waited.
                    let g = self.stderr.lock().unwrap();
                    if g.iter().any(|l| l.contains(needle)) {
                        return Ok(());
                    }
                }
            }
        }
        Err(format!(
            "marker {:?} did not appear within {:?}",
            needle, timeout
        ))
    }

    /// Number of stderr lines containing `needle` recorded so far.
    pub fn count_marker(&self, needle: &str) -> usize {
        self.stderr
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains(needle))
            .count()
    }

    /// Snapshot of the entire stderr buffer.
    pub fn stderr_dump(&self) -> Vec<String> {
        self.stderr.lock().unwrap().clone()
    }
}

impl Drop for MacHarness {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Kill the Vite we spawned (if any) — leaves an externally-managed
        // Vite alone so iterative `npm run dev` workflows aren't disrupted.
        if let Some(vc) = self.vite_child.as_mut() {
            // Best-effort group kill: spawn-launched npm forks a node child
            // that holds the listening socket. SIGKILL on npm alone often
            // strands the node grandchild. `pkill -P pid` walks descendants.
            let pid = vc.id();
            let _ = Command::new("pkill").args(["-P", &pid.to_string()]).status();
            let _ = vc.kill();
            let _ = vc.wait();
        }
        // Restore the user's _local/config.toml.
        if let Some(bak) = &self.config_backup {
            let _ = std::fs::copy(bak, &self.config_target);
        } else if self.config_target.exists() {
            let _ = std::fs::remove_file(&self.config_target);
        }
    }
}

/// Press a global hotkey via AppleScript / `osascript`. Examples:
///   - `key code 4 using option down` (Option + H)
///   - `key code 36 using {command down}` (Command + Return)
///   - `keystroke "r" using {control down, command down}`
///
/// Requires Accessibility permission for the parent terminal AND Automation
/// permission for Terminal → System Events. See README_E2E.md.
pub fn press_hotkey(applescript: &str) -> Result<(), String> {
    let full = format!(
        "tell application \"System Events\"\n\
            {}\n\
        end tell",
        applescript
    );
    let out = Command::new("osascript")
        .arg("-e")
        .arg(&full)
        .output()
        .map_err(|e| format!("osascript spawn failed: {}", e))?;
    if !out.status.success() {
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        // TCC error code 1002 = errAEEventNotPermitted. macOS blocked our
        // synthetic key event because the calling Terminal app is missing
        // either Accessibility OR Automation permission. Give the user the
        // exact steps so they don't have to chase TCC docs.
        let hint = if stderr_str.contains("(-1002)")
            || stderr_str.contains("(1002)")
            || stderr_str.contains("not allowed to send keystrokes")
            || stderr_str.contains("不允许发送按键")
        {
            "\n\n  >>> macOS TCC blocked the keystroke (errAEEventNotPermitted, 1002).\n  \
             >>> Fix in System Settings → Privacy & Security:\n  \
                 1. Accessibility    → add and ENABLE your terminal app (Terminal.app,\n  \
                                       iTerm.app, VSCode, etc. — whichever is running\n  \
                                       `cargo test`)\n  \
                 2. Automation       → expand your terminal app → enable \"System Events\"\n  \
             >>> After granting, fully QUIT and relaunch the terminal — TCC caches\n  \
             >>> the deny decision for the lifetime of the process.\n  \
             >>> Smoke check (should print 'pong'):\n  \
                 osascript -e 'tell application \"System Events\" to keystroke \"\"' \\\n  \
                            -e 'log \"pong\"' 2>&1\n"
        } else {
            ""
        };
        return Err(format!(
            "osascript exit {:?}, stderr={}{}",
            out.status, stderr_str, hint
        ));
    }
    Ok(())
}

/// Optional preflight you can call from a test's beforeEach to fail fast with
/// a clear message if TCC will reject the upcoming `press_hotkey`. Does NOT
/// synthesize any input — just verifies osascript can `tell System Events`.
pub fn assert_applescript_works() -> Result<(), String> {
    // `count processes` is harmless and requires the same Automation permission
    // bit that `keystroke` does. If TCC is going to block us, this trips first.
    press_hotkey("count processes")
}

/// Default test config — mirrors the Windows harness's DEFAULT_TOML so both
/// platforms have a comparable baseline. Uses fake keys; tests that need real
/// LLM/ASR responses should install mocks via bootstrap_spec.
pub fn default_test_config_toml() -> String {
    r#"[app]
language = "Auto"
programming_language = "Python"
max_history_rounds = 5

[overlay]
opacity = 0.95
position = "top-right"

[llm]
provider = "openai"
api_key = "harness-fake-key"
model = "gpt-5"

[asr]
provider = "volcano_ark"
access_key = "harness-fake-access"
app_key = "harness-fake-app"
language = "zh-CN"
"#
    .to_string()
}
