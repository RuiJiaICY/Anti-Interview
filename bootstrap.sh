#!/usr/bin/env bash
# AntiInterview dev bootstrap (macOS / Linux).
#
# Run from the repo root:
#   ./bootstrap.sh
#
# What it does:
#   1. Checks Node / Rust / Xcode CLT are present (does NOT install them —
#      prints the right command if missing).
#   2. Runs `npm install` under src-ui/.
#   3. Seeds _local/config.toml from _local/config.toml.example if missing.
#   4. Prints next steps.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")" && pwd)"

green()  { printf '\033[32m%s\033[0m\n' "$1"; }
red()    { printf '\033[31m%s\033[0m\n' "$1"; }
yellow() { printf '\033[33m%s\033[0m\n' "$1"; }
cyan()   { printf '\033[36m%s\033[0m\n' "$1"; }

ok=1

check_tool() {
  local name="$1" cmd="$2" hint="$3"
  if command -v "$cmd" >/dev/null 2>&1; then
    green "  [OK] $name -> $(command -v "$cmd")"
  else
    red "  [MISSING] $name"
    yellow "    $hint"
    ok=0
  fi
}

cyan ""
cyan "=== 1. Toolchain check ==="
check_tool "Node.js" "node"  "Install Node 18+: brew install node  (or https://nodejs.org)"
check_tool "Rust"    "rustc" "Install: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh  (rust-toolchain.toml auto-selects 1.95)"

case "$(uname -s)" in
  Darwin)
    if xcode-select -p >/dev/null 2>&1; then
      green "  [OK] Xcode Command Line Tools -> $(xcode-select -p)"
    else
      red "  [MISSING] Xcode Command Line Tools"
      yellow "    Install: xcode-select --install"
      ok=0
    fi
    ;;
  Linux)
    yellow "  [NOTE] Linux is not an officially supported target (no screen-share stealth)."
    yellow "         You can still build, but make sure build-essential / pkg-config / libwebkit2gtk-4.1-dev / libssl-dev / libasound2-dev are installed."
    ;;
esac

if [ "$ok" -ne 1 ]; then
  echo
  red "Fix the missing tools above, then rerun ./bootstrap.sh"
  exit 1
fi

cyan ""
cyan "=== 2. npm install (src-ui) ==="
(cd "$REPO_ROOT/src-ui" && npm install)

cyan ""
cyan "=== 3. Seed _local/config.toml ==="
cfg_dir="$REPO_ROOT/_local"
cfg_path="$cfg_dir/config.toml"
cfg_example="$cfg_dir/config.toml.example"
mkdir -p "$cfg_dir"
if [ -f "$cfg_path" ]; then
  green "  _local/config.toml already exists — left untouched."
elif [ -f "$cfg_example" ]; then
  cp "$cfg_example" "$cfg_path"
  green "  Copied _local/config.toml.example -> _local/config.toml"
else
  yellow "  WARNING: _local/config.toml.example not found, skipped."
fi

cyan ""
cyan "=== Done ==="
cyan "Next:"
echo "  1. Edit _local/config.toml — fill in [llm] api_key (see README)."
echo "  2. Run the app:"
echo "       ./src-ui/node_modules/.bin/tauri dev"
