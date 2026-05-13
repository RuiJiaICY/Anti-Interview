import { defineConfig } from '@playwright/test';

// Two projects, two strict purposes:
//   * `mocked-web` runs the historic Tauri-mock UI integration suite via Vite.
//     Cheap, hermetic, runs in CI on every PR. NOT counted as full E2E
//     (see E2E_IMPLEMENTATION_PLAN.md §3 — these are T1). Vite lifecycle is
//     owned by Playwright's project-level webServer below.
//
//   * `desktop-runtime` drives the real anti-interview binary (built with
//     --features e2e-harness) over CDP. The harness module under
//     tests/runtime/harness/binary.ts owns Vite startup itself so it can
//     co-launch the Rust binary at the right time (binary's devUrl points
//     to :5174 in debug builds). NO project-level webServer here — letting
//     Playwright auto-start Vite would silently mask the harness path.
//
// To run desktop-runtime, build the harness binary first:
//   cd src-tauri && cargo build --features e2e-harness
// Then:
//   npx playwright test --project=desktop-runtime
//
// Tests under tests/runtime/{windows,macos}/ self-skip when the platform
// doesn't match — desktop-runtime is the same project on both OSes.

export default defineConfig({
  testDir: './tests',
  timeout: 60_000,
  retries: 0,
  reporter: process.env.CI ? 'github' : 'list',
  projects: [
    {
      name: 'mocked-web',
      testDir: './tests/mocked',
      use: {
        browserName: 'chromium',
        viewport: { width: 780, height: 600 },
        headless: true,
        baseURL: 'http://localhost:5174',
      },
      // Project-level webServer (Playwright ≥ 1.36): scoped to mocked-web
      // only. desktop-runtime intentionally has none — the harness owns Vite.
      // Note: Playwright currently flattens project-level webServer into the
      // top-level config at runtime, so this still spins up on a bare run.
      // The desktop-runtime path defends against that by spawning its own
      // Vite under a clean port if needed — see harness/binary.ts.
    },
    {
      name: 'desktop-runtime',
      testDir: './tests/runtime',
      timeout: 90_000,
      // Hard-cap to 1 worker. Each test in this project spawns the real
      // anti-interview.exe binding CDP port 9223 + Vite on :5174, mutates
      // _local/config.toml. Parallel workers collide on all three.
      workers: 1,
      fullyParallel: false,
      use: {
        browserName: 'chromium',
        headless: true,
      },
    },
  ],
  // Top-level webServer fires only when at least one selected project
  // declares baseURL pointing at it. desktop-runtime has no baseURL so this
  // block stays inert during `--project=desktop-runtime`. Anchored to the
  // mocked-web baseURL so a bare `playwright test` still spins it up.
  webServer:
    process.argv.some((a) => a.includes('desktop-runtime'))
      ? undefined
      : {
          command: 'npm run dev',
          url: 'http://localhost:5174',
          reuseExistingServer: !process.env.CI,
          timeout: 60_000,
          stdout: 'ignore',
          stderr: 'pipe',
        },
});
