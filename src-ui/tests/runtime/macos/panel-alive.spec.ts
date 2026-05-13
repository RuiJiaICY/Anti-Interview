// macOS T2 placeholder.
//
// WKWebView does not expose Chrome DevTools Protocol the way WebView2 does
// on Windows, so the Playwright + CDP harness from `harness/binary.ts` will
// not work on darwin. The macOS desktop runtime tests instead live in Rust
// under `src-tauri/tests/mac_only/test_e2e_*.rs` (gated by `cfg(feature =
// "e2e-harness")` AND `cfg(target_os = "macos")`), which exercise the same
// control-plane commands directly.
//
// This stub exists so:
//   - `npx playwright test --project=desktop-runtime` does not silently pass
//     by finding zero mac specs and reporting success.
//   - The skip message tells the dev exactly which Rust file covers the gap.
//
// When/if a Safari WebInspector → Playwright adapter ships, replace this
// stub with real darwin specs.

import { test } from '@playwright/test';

test.describe('macos runtime: NSPanel + capture exclude overlay', () => {
  test.skip(
    process.platform !== 'darwin',
    'macos-only runtime suite; this entire describe block is skipped on win32',
  );

  test('placeholder — see src-tauri/tests/mac_only/test_e2e_macos.rs', async () => {
    test.fail(
      true,
      'macOS desktop-runtime via Playwright/CDP is not yet wired. ' +
        'Run: cargo test --features e2e-harness --features mac-only ' +
        '--test test_e2e_macos via the LAN Mac sync path. ' +
        'Tracking: §10.6 / §10.7 (panel alive, capture excludes overlay).',
    );
  });
});
