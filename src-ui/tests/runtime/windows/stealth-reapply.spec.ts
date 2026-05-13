// T2 Desktop Runtime E2E — Phase 2 P0 W-stealth (per coverage matrix).
//
// The plan §2.3 W1/W2 risk: Windows stealth bits drift after window events
// (move/resize/stage change). Code mitigates this in two places:
//   - lib.rs::on_window_event re-runs apply_win32_stealth on
//     Focused/Resized/Moved.
//   - commands.rs::set_stage re-runs apply_win32_stealth + apply_display_affinity
//     after every set_size.
//
// This spec proves the runtime invariant: after each of those events, the
// snapshot still reports display_affinity_excluded, WS_EX_LAYERED set,
// WS_EX_TOOLWINDOW set, WS_EX_NOACTIVATE controlled by FOCUSABLE.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

const WS_EX_TOOLWINDOW = 0x00000080;
const WS_EX_LAYERED    = 0x00080000;
const WS_EX_TRANSPARENT = 0x00000020;
const WS_EX_NOACTIVATE = 0x08000000;

const stealthOk = (winEx: number) =>
  (winEx & WS_EX_TOOLWINDOW) === WS_EX_TOOLWINDOW &&
  (winEx & WS_EX_LAYERED) === WS_EX_LAYERED;

test.describe('windows runtime: stealth reapply invariants', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
  });

  test.afterEach(async () => {
    await h?.shutdown();
  });

  test('display_affinity + ex-style bits hold through stage transitions', async () => {
    const initial = await h.api.windowSnapshot();
    expect(initial.display_affinity_excluded).toBe(true);
    expect(stealthOk(initial.win_ex_style)).toBe(true);

    // setStage invokes the backend's set_stage which calls apply_win32_stealth
    // + apply_display_affinity again. Sweep through the height-changing stages
    // and verify both invariants hold after each.
    const stages = ['thinking', 'complete', 'audio', 'settings', 'idle'] as const;
    for (const stage of stages) {
      await h.page.evaluate((s) => (window as any).electronAPI.setStage(s), stage);
      const snap = await h.api.windowSnapshot();
      expect(snap.display_affinity_excluded, `affinity after setStage(${stage})`).toBe(true);
      expect(stealthOk(snap.win_ex_style), `ex-style after setStage(${stage})`).toBe(true);
      // The window height must have actually changed for that stage.
      const expectedH =
        stage === 'thinking' ? 200 :
        stage === 'complete' ? 600 :
        stage === 'audio' ? 650 :
        stage === 'settings' ? 480 :
        48;
      expect(snap.logical_height, `height after setStage(${stage})`).toBe(expectedH);
    }
  });

  test('move_window does not drop stealth bits', async () => {
    const before = await h.api.windowSnapshot();
    expect(before.display_affinity_excluded).toBe(true);

    await h.page.evaluate(() => (window as any).electronAPI.moveWindow(40, 20));
    // Tauri's WindowEvent::Moved is async — the on_window_event handler
    // reapplies stealth shortly after. Poll briefly.
    await expect
      .poll(async () => (await h.api.windowSnapshot()).display_affinity_excluded, {
        timeout: 1_500,
      })
      .toBe(true);

    const after = await h.api.windowSnapshot();
    expect(stealthOk(after.win_ex_style)).toBe(true);
    expect(after.outer_x).toBe(before.outer_x + 40);
    expect(after.outer_y).toBe(before.outer_y + 20);
  });

  test('set_focusable toggles WS_EX_NOACTIVATE without losing other bits', async () => {
    // Start: focusable=false → WS_EX_NOACTIVATE present.
    const start = await h.api.windowSnapshot();
    expect((start.win_ex_style & WS_EX_NOACTIVATE) === WS_EX_NOACTIVATE).toBe(true);
    expect(start.focusable).toBe(false);

    await h.page.evaluate(() => (window as any).electronAPI.setFocusable(true));
    await expect
      .poll(async () => (await h.api.windowSnapshot()).focusable, { timeout: 1_500 })
      .toBe(true);
    const focused = await h.api.windowSnapshot();
    expect(focused.win_ex_style & WS_EX_NOACTIVATE).toBe(0); // bit cleared
    expect(stealthOk(focused.win_ex_style)).toBe(true);
    expect(focused.display_affinity_excluded).toBe(true);

    await h.page.evaluate(() => (window as any).electronAPI.setFocusable(false));
    await expect
      .poll(async () => (await h.api.windowSnapshot()).focusable, { timeout: 1_500 })
      .toBe(false);
    const refrozen = await h.api.windowSnapshot();
    expect((refrozen.win_ex_style & WS_EX_NOACTIVATE) === WS_EX_NOACTIVATE).toBe(true);
    expect(refrozen.display_affinity_excluded).toBe(true);
  });

  test('set_ignore_cursor toggles WS_EX_TRANSPARENT (click-through)', async () => {
    const start = await h.api.windowSnapshot();
    // Default ignore_cursor=true so WS_EX_TRANSPARENT is set.
    expect(start.ignore_cursor).toBe(true);
    expect((start.win_ex_style & WS_EX_TRANSPARENT) === WS_EX_TRANSPARENT).toBe(true);

    await h.page.evaluate(() =>
      (window as any).__TAURI_INTERNALS__.invoke('set_ignore_cursor', { ignore: false }),
    );
    await expect
      .poll(async () => (await h.api.windowSnapshot()).ignore_cursor, { timeout: 1_500 })
      .toBe(false);
    const interactive = await h.api.windowSnapshot();
    expect(interactive.win_ex_style & WS_EX_TRANSPARENT).toBe(0);
    expect(interactive.display_affinity_excluded).toBe(true);

    await h.page.evaluate(() =>
      (window as any).__TAURI_INTERNALS__.invoke('set_ignore_cursor', { ignore: true }),
    );
    await expect
      .poll(async () => (await h.api.windowSnapshot()).ignore_cursor, { timeout: 1_500 })
      .toBe(true);
  });
});
