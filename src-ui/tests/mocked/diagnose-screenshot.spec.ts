/**
 * Diagnostic: capture the rendered TopBar for visual inspection.
 * Not a real test — just produces test-results/topbar-actual.png
 * so a human (or this AI) can look at what the user sees.
 */
import { test } from '@playwright/test';

test('capture topbar screenshot at exact Tauri window size (780x48)', async ({ page }) => {
  // Mock Tauri runtime so the app actually boots
  await page.addInitScript(() => {
    (window as any).__TAURI_OS_PLUGIN_INTERNALS__ = {
      platform: 'windows', eol: '\r\n', version: '10.0', family: 'windows',
      arch: 'x86_64', hostname: 'h', locale: 'en-US', type: 'Windows_NT',
    };
    (window as any).__TAURI_INTERNALS__ = {
      transformCallback: (cb: Function) => 1,
      invoke: async (cmd: string, _args: any) => {
        if (cmd === 'plugin:os|platform') return 'windows';
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'get_config') {
          return {
            app: { language: 'Auto', programming_language: 'Python', max_history_rounds: 5 },
            overlay: { opacity: 0.95, position: 'top-right' },
            llm: { provider: 'openai', api_key: '', model: 'gpt-5', base_url: '', api_version: '', extra_headers: [] },
            asr: { provider: 'volcano_ark', access_token: '', app_id: '', language: 'zh-CN', ws_url: '' },
          };
        }
        return null;
      },
    };
  });

  // Match the actual Tauri overlay window size from tauri.conf.json
  await page.setViewportSize({ width: 780, height: 48 });
  await page.goto('/');
  await page.waitForSelector('.topbar', { timeout: 10_000 });
  await page.waitForTimeout(300);

  await page.screenshot({
    path: 'test-results/topbar-actual-780x48.png',
    fullPage: false,
  });

  // Also a wider one so we can read everything
  await page.setViewportSize({ width: 780, height: 200 });
  await page.screenshot({
    path: 'test-results/topbar-actual-780x200.png',
    fullPage: false,
  });
});
