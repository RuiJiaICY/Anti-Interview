**English** | [简体中文](SETUP.zh-CN.md)

---

# Setup Guide

Detailed environment setup, troubleshooting, and from-zero install
walkthroughs. For a high-level intro see the
[main README](../README.md).

---

## System requirements

| OS      | Minimum version                | Notes                                     |
| ------- | ------------------------------ | ----------------------------------------- |
| Windows | Windows 10 1809+ / Windows 11  | Required for `WDA_EXCLUDEFROMCAPTURE`.    |
| macOS   | 12.3+                          | Set in [`tauri.conf.json`](../src-tauri/tauri.conf.json) `minimumSystemVersion`. |
| Linux   | Untested                       | Builds but stealth features are no-ops.   |

Disk: ~3 GB for `target/` after a full debug build. Release build adds
~500 MB more.

---

## Toolchain

| Tool       | Version | Why                                                   |
| ---------- | ------- | ----------------------------------------------------- |
| Node.js    | 18+ (LTS recommended, tested with v22) | Vite dev server + Tauri CLI.            |
| Rust       | 1.95.0 (pinned in [`rust-toolchain.toml`](../rust-toolchain.toml)) | rustup auto-selects when you `cd` into the repo. |
| MSVC (Win) | VS 2022 with `Microsoft.VisualStudio.Workload.VCTools` | Linker + Windows SDK libs. |
| Xcode CLT (Mac) | latest          | clang + frameworks for screen-capture / NSPanel.      |

Check what you have:

```powershell
node --version
npm --version
rustc --version
cargo --version
# Windows: verify MSVC is installed
& "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe" `
    -latest -products * `
    -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
    -property installationPath
```

---

## Windows — from zero

### 1. Visual Studio 2022 with C++ workload

If `vswhere` returned nothing in the check above, install the build
tools. Either the full IDE or the standalone Build Tools both work:

```powershell
# Full IDE (Community is free)
winget install Microsoft.VisualStudio.2022.Community --override `
  "--quiet --wait --add Microsoft.VisualStudio.Workload.NativeDesktop --includeRecommended"

# OR build tools only (smaller, no IDE)
winget install Microsoft.VisualStudio.2022.BuildTools --override `
  "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

This downloads several GB and runs 10-30 minutes.

### 2. Rust

```powershell
winget install --id Rustlang.Rustup -e
```

Rustup auto-installs the stable toolchain (currently 1.95.0). Restart
your shell so `%USERPROFILE%\.cargo\bin` lands on `PATH`, then verify:

```powershell
rustc --version
cargo --version
```

When you first `cd` into this repo, rustup will read
[`rust-toolchain.toml`](../rust-toolchain.toml) and download the exact
pinned version (1.95.0) if you don't have it.

### 3. Node.js

```powershell
winget install OpenJS.NodeJS.LTS
```

### 4. Clone + install JS deps

```powershell
git clone <repo-url> AntiInterview
cd AntiInterview\src-ui
npm install
cd ..
```

### 5. Configure

```powershell
mkdir _local
notepad _local\config.toml
```

Paste a config block — see the [Configuration section of the
README](../README.md#configuration) for full provider examples.

### 6. Run

A plain PowerShell window will fail at link time with
`could not open 'MSVCRT.lib'` because MSVC env vars aren't set. Three
options, in order of convenience:

**Option A — Developer PowerShell for VS 2022.** Open it from the Start
menu. Then:

```powershell
cd D:\path\to\AntiInterview
.\src-ui\node_modules\.bin\tauri.cmd dev
```

**Option B — wrapper batch file (recommended for repeat dev).**

Save this as `_local\run-dev.bat`:

```bat
@echo off
call "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Auxiliary\Build\vcvarsall.bat" x64
if errorlevel 1 exit /b 1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
cd /d %~dp0\..
src-ui\node_modules\.bin\tauri.cmd dev
```

Adjust the `Enterprise` to `Community` / `Professional` / `BuildTools`
to match your edition. Then:

```powershell
& "D:\path\to\AntiInterview\_local\run-dev.bat"
```

**Option C — manually set `LIB` / `INCLUDE`** in your PowerShell
profile. More fragile across MSVC updates; skip unless you know what
you're doing.

The first `cargo build` compiles 400+ crates and takes 5-15 minutes on
modern hardware. Subsequent runs are incremental.

---

## macOS — from zero

### 1. Xcode Command Line Tools

```bash
xcode-select --install
```

A GUI prompt walks you through the ~1 GB install.

### 2. Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustc --version
```

### 3. Node.js

```bash
# via Homebrew
brew install node

# or via nvm
curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.1/install.sh | bash
nvm install --lts
```

### 4. Clone + install + configure

```bash
git clone <repo-url> AntiInterview
cd AntiInterview/src-ui && npm install && cd ..
mkdir _local
$EDITOR _local/config.toml
```

### 5. Run

```bash
./src-ui/node_modules/.bin/tauri dev
```

On first launch macOS will ask for **microphone** and **screen
recording** permissions — both are required for the voice and capture
flows respectively. Grant them in System Settings → Privacy &
Security, then quit and relaunch the app so it picks up the new TCC
permissions.

---

## Configuration file location

Debug builds (`tauri dev`) look at `<repo>/_local/config.toml` **first**.
If absent, they fall back to the OS path. Release builds only use the OS
path.

| OS      | Path                                                         |
| ------- | ------------------------------------------------------------ |
| Windows | `%APPDATA%\anti_interview\config.toml`                       |
| macOS   | `~/Library/Application Support/anti_interview/config.toml`   |
| Linux   | `~/.config/anti_interview/config.toml`                       |

The `_local/` override is the recommended dev workflow — credentials
travel with the source tree across machines but never reach the remote
(gitignored).

Schema lives in [`src-tauri/src/config.rs`](../src-tauri/src/config.rs);
the README has provider-matrix tables.

---

## Building a release artifact

```bash
# Windows -> .exe installer
.\src-ui\node_modules\.bin\tauri.cmd build
# Output: src-tauri\target\release\bundle\nsis\AntiInterview_<version>_x64-setup.exe

# macOS -> .app and .dmg
./src-ui/node_modules/.bin/tauri build
# Output: src-tauri/target/release/bundle/macos/ and .../dmg/
```

Code signing is **not** configured by default. For Windows, sign the
NSIS output with `signtool` post-build. For macOS, populate
`bundle.macOS.signingIdentity` in `tauri.conf.json` and provide
notarization credentials via the
[`tauri-action`](https://github.com/tauri-apps/tauri-action) env vars.

---

## Troubleshooting

### `rust-lld: error: could not open 'MSVCRT.lib'` / `legacy_stdio_definitions.lib` / `OLDNAMES.lib`

The MSVC environment isn't loaded. Use the Developer PowerShell or the
wrapper batch in [Option B](#6-run) above.

### `Couldn't recognize the current folder as a Tauri project`

You ran `tauri dev` from a directory whose subtree doesn't contain
`tauri.conf.json`. Run it from the repo root (the CLI searches
subfolders). `src-tauri/` is also fine; `src-ui/` is **not** because
it's a sibling, not an ancestor of `src-tauri/`.

### `npm error could not determine executable to run`

You ran `npx tauri` outside `src-ui/` and there's no `tauri` package
installed at the cwd. Either `cd src-ui` first, or call the local
binary directly:
`.\src-ui\node_modules\.bin\tauri.cmd dev` from the repo root.

### `cargo: command not found` / `'cargo' is not recognized`

Rustup wrote to `%USERPROFILE%\.cargo\bin` in user `PATH`, but your
current shell session was opened before that change. Close and reopen
the terminal, or `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"`
in PowerShell for a one-shot.

### Frontend toast: `no_api_key`

`[llm].api_key` is empty in `_local/config.toml` (or the OS config). Fill
it in and restart the dev server — `set_config` doesn't currently flush
the in-memory provider, so a fresh process is required after editing
the file.

### Frontend toast: `no_asr_key`

You hit `Ctrl+A` but `[asr].access_key` or `[asr].app_key` is empty.
Either configure Doubao credentials, or just use the screenshot path
(`Ctrl+H` → `Ctrl+Enter`).

### `model` error 404 against Azure

You're hitting `gpt-5.x` with `provider = "azure_openai"`. Those
deployments only expose `/openai/responses` — switch to
`provider = "azure_responses"`.

### Hotkeys do nothing

Open DevTools in the overlay (right-click → Inspect) and check the
console for `[shortcuts]` logs. The most common cause is another app
holding the same global combo (e.g. another `Ctrl+H`). Failed
registrations are listed in the report logged at startup —
[`src-ui/src/lib/shortcuts.ts`](../src-ui/src/lib/shortcuts.ts).

### Mac mic / capture permission prompts never appear

macOS only prompts on the first attempt per code-signed bundle ID. For
unsigned dev builds (`tauri dev`), the prompt may not fire — open
System Settings → Privacy & Security and add the dev binary
(`src-tauri/target/debug/anti-interview`) manually under Microphone
and Screen Recording.

---

## Running the test suite

See [Testing in the README](../README.md#testing) for the matrix. The
detailed coverage breakdown — per-command, per-flow, per-platform — is
in [`E2E_COVERAGE_MATRIX.yaml`](../E2E_COVERAGE_MATRIX.yaml).

```powershell
# T0 — Rust unit + contract
cd src-tauri && cargo test

# T1 — mocked Playwright (no real binary)
cd src-ui && npx playwright test --project=mocked-web

# T2 — desktop runtime (real binary, real IPC, mock LLM / ASR)
cd src-ui && npx playwright test --project=desktop-runtime
```

T2 specs spawn a fresh Tauri binary per scenario via
[`tests/runtime/`](../src-ui/tests/runtime/) — they require the
`e2e-harness` cargo feature, which the harness toggles automatically.
