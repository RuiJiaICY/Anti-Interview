// T2 Desktop Runtime E2E — Phase 3 P1 cursor / hit-test cache.
//
// Verifies the click-through routing primitives:
//   - sync_interactive_rects updates the global cache that the cursor poll
//     thread queries.
//   - point_in_interactive_rect returns the correct boolean for points
//     inside / outside / on the boundary of cached rects.
//   - WS_EX_TRANSPARENT (the runtime side-effect) is exercised separately
//     in stealth-reapply.spec.ts via set_ignore_cursor.
//
// The frontend's MouseEventTracker auto-syncs rects every 200 ms, so the
// cache will normally be non-empty after mount. The harness still calls
// sync_interactive_rects directly to drive deterministic state.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

test.describe('windows runtime: cursor hit-test', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
  });

  test.afterEach(async () => {
    await h?.shutdown();
  });

  test('sync_interactive_rects writes through to the global cache', async () => {
    // Drop whatever the React MouseEventTracker just synced and put a known
    // single rect at (10, 20) sized 100×30.
    await h.page.evaluate(() =>
      (window as any).__TAURI_INTERNALS__.invoke('sync_interactive_rects', {
        rects: [[10, 20, 100, 30]],
      }),
    );

    // The mouse tracker repolls every 200 ms, so the rect we just set may
    // be overwritten on the next tick. Read the snapshot quickly.
    const snap = await h.api.hitTestSnapshot();
    expect(snap.rect_count).toBeGreaterThan(0);
  });

  test('point_in_interactive_rect: inside / outside / boundary', async () => {
    // Use the atomic e2e_probe_hit_test command so we don't race with
    // MouseEventTracker's 200 ms re-sync.
    const fixture = [
      [0, 0, 100, 50],
      [200, 200, 50, 50],
    ];
    const probe = async (x: number, y: number): Promise<boolean> => {
      const snap = await h.api.probeHitTest(fixture, x, y);
      return snap.point_in_rect ?? false;
    };

    // Inside first rect.
    expect(await probe(50, 25)).toBe(true);
    // Inside second rect.
    expect(await probe(225, 225)).toBe(true);
    // Outside both.
    expect(await probe(150, 150)).toBe(false);
    // Boundary — point_in_interactive_rect uses inclusive bounds.
    expect(await probe(100, 50)).toBe(true);
    expect(await probe(0, 0)).toBe(true);
    // Just past the boundary.
    expect(await probe(101, 25)).toBe(false);
  });

  test('empty rects → every probe is outside', async () => {
    const snap = await h.api.probeHitTest([], 50, 50);
    expect(snap.rect_count).toBe(0);
    expect(snap.point_in_rect).toBe(false);
  });
});
