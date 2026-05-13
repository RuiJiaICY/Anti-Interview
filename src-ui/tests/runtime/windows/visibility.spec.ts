// T2 Desktop Runtime E2E — Phase 3 P1 toggle_visibility.
//
// Verifies that toggle_visibility flips the InnerState.visible flag and the
// underlying overlay window is shown/hidden. We can't easily assert "the
// pixel is visible to the user" via CDP, but we CAN assert the state flip
// (commands.rs writes `s.visible = !s.visible;`) which is the contract the
// frontend relies on.

import { test, expect } from '@playwright/test';
import { launchHarness, type RuntimeHarness } from '../harness/binary';

test.describe('windows runtime: toggle_visibility', () => {
  test.skip(process.platform !== 'win32', 'Windows-only runtime suite');

  let h: RuntimeHarness;

  test.beforeEach(async () => {
    h = await launchHarness();
    await h.api.resetRuntimeState();
  });

  test.afterEach(async () => {
    if (h) await h.shutdown();
  });

  test('toggle flips visible flag in InnerState', async () => {
    const before = await h.api.stateSnapshot();
    expect(before.visible).toBe(true);

    await h.page.evaluate(() => (window as any).electronAPI.toggleVisibility());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).visible, { timeout: 1_500 })
      .toBe(false);

    await h.page.evaluate(() => (window as any).electronAPI.toggleVisibility());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).visible, { timeout: 1_500 })
      .toBe(true);
  });

  test('after toggle hide → show, stealth bits remain applied', async () => {
    await h.page.evaluate(() => (window as any).electronAPI.toggleVisibility());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).visible, { timeout: 1_500 })
      .toBe(false);

    await h.page.evaluate(() => (window as any).electronAPI.toggleVisibility());
    await expect
      .poll(async () => (await h.api.stateSnapshot()).visible, { timeout: 1_500 })
      .toBe(true);

    // The on_window_event reapply runs on Focused/Resized/Moved, NOT on
    // Show/Hide directly. Stealth bits should persist nonetheless because
    // they were never cleared in the first place.
    const win = await h.api.windowSnapshot();
    expect(win.display_affinity_excluded).toBe(true);
  });
});
