/**
 * TopBar Status Area — Overflow Test
 *
 * Renders the TopBar layout in a real Chromium browser at exactly 780 × 200 px
 * (matching the Tauri overlay window width) and checks that EVERY possible
 * status / toast message can be displayed without text truncation.
 *
 * How it works:
 *   1. Reads the real global.css + topbar.css from src/styles/
 *   2. Builds static HTML that reproduces the TopBar flex layout
 *      (logo + divider + 4 action buttons + status-area + right-actions)
 *   3. Injects the target message into .topbar-status-area
 *   4. Asserts  element.scrollWidth <= element.clientWidth  (no truncation)
 *
 * Run:  npx playwright test
 */

import { test, expect } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// ─── All status messages that can appear in the status area ─────────────────

interface StatusMessage {
  text: string;
  /** 'state' = normal status (.topbar-state), 'toast' = toast notification (.topbar-toast) */
  kind: 'state' | 'toast';
  /** CSS class for color: ready/thinking/error (state) or error/warning/info/accent (toast) */
  cssClass: string;
  /** Origin / source of this message */
  source: string;
}

const ALL_MESSAGES: StatusMessage[] = [
  // ── Normal state indicators (from STATUS_ZH in App.tsx) ──
  { text: '就绪',        kind: 'state', cssClass: 'ready',    source: 'STATUS_ZH' },
  { text: '思考中...',    kind: 'state', cssClass: 'thinking', source: 'STATUS_ZH' },
  { text: '完成',        kind: 'state', cssClass: 'ready',    source: 'STATUS_ZH' },
  { text: '连接中...',    kind: 'state', cssClass: 'thinking', source: 'STATUS_ZH' },
  { text: '离线',        kind: 'state', cssClass: 'error',    source: 'STATUS_ZH' },
  { text: '已截图',      kind: 'state', cssClass: 'ready',    source: 'STATUS_ZH' },
  { text: '截图中...',    kind: 'state', cssClass: 'thinking', source: 'STATUS_ZH' },
  { text: '提取中...',    kind: 'state', cssClass: 'thinking', source: 'STATUS_ZH' },

  // ── Error toasts (from mapErrorMessage in useIpcEvents.ts) ──
  { text: '免费次数已用完，请输入激活码',       kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '额度已用完，请续费',               kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '会话已过期，正在重新连接...',       kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '套餐已过期，请购买新激活码',        kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '会话丢失，正在重新获取...',         kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '当前套餐不支持此模型',             kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '截图文件过大，请缩小截图区域',      kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '语音会话已过期，请重新开启',        kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '语音会话异常，请重新开启',          kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '网络连接失败，请检查网络',          kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '请求超时，请重试',                kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '服务暂时不可用，请稍后重试',        kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '认证失败，正在重新连接...',         kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: 'AI 服务异常，请重试',              kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },
  { text: '操作失败，请重试',                kind: 'toast', cssClass: 'error', source: 'mapErrorMessage' },

  // ── User-action toasts (from showToast calls in App.tsx) ──
  { text: '麦克风权限被拒绝，请在系统设置中允许', kind: 'toast', cssClass: 'error',   source: 'App.tsx' },
  { text: '语音模式启动失败',                  kind: 'toast', cssClass: 'error',   source: 'App.tsx' },
  { text: '请先截图或说话，再按 Ctrl+Enter 解题', kind: 'toast', cssClass: 'warning', source: 'App.tsx' },
  { text: '正在解题中，请等待完成...',           kind: 'toast', cssClass: 'warning', source: 'App.tsx' },
  { text: '语音模式已开启，开始说话...',         kind: 'toast', cssClass: 'accent',  source: 'App.tsx' },
  { text: '语音模式已关闭',                    kind: 'toast', cssClass: 'info',    source: 'App.tsx' },
  { text: '已清除所有内容',                    kind: 'toast', cssClass: 'info',    source: 'App.tsx' },
  { text: '快捷键注册失败，请检查是否有冲突',    kind: 'toast', cssClass: 'warning', source: 'App.tsx' },
];

// ─── HTML builder ───────────────────────────────────────────────────────────

// File moved from tests/ to tests/mocked/ — extra `..` to reach src-ui root.
const CSS_DIR = path.resolve(__dirname, '..', '..', 'src', 'styles');

function readCss(): string {
  const globalCss = fs.readFileSync(path.join(CSS_DIR, 'global.css'), 'utf-8');
  const topbarCss = fs.readFileSync(path.join(CSS_DIR, 'topbar.css'), 'utf-8');
  return globalCss + '\n' + topbarCss;
}

/**
 * Build a complete HTML page that reproduces the real TopBar flex layout.
 * Uses placeholder <span> for Lucide icons (same 13×13 size) so that
 * the space occupied by buttons is realistic.
 */
function buildPage(msg: StatusMessage): string {
  const css = readCss();

  const statusContent = msg.kind === 'toast'
    ? `<span class="topbar-toast ${msg.cssClass}" id="target">
         <span class="topbar-toast-dot"></span>${msg.text}
       </span>`
    : `<span class="topbar-state ${msg.cssClass}" id="target">${msg.text}</span>`;

  return /* html */ `<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <style>
    ${css}
    .ico { display: inline-block; width: 13px; height: 13px; flex-shrink: 0; }
    .logo-ico { display: inline-flex; align-items: center; justify-content: center;
                width: 22px; height: 22px; background: var(--accent-green); border-radius: 50%; }
  </style>
</head>
<body>
  <div style="padding:2px;">
    <div class="topbar">
      <!-- Left group -->
      <div class="topbar-side topbar-side-left">
        <div class="topbar-logo">
          <div class="logo-ico"><span class="ico"></span></div>
          <span class="name">AntiInterview</span>
        </div>
        <div class="topbar-divider"></div>
      </div>

      <!-- Center: action buttons -->
      <div class="topbar-actions">
        <button class="topbar-btn"><span class="ico"></span>截图<span class="kbd">^H</span></button>
        <button class="topbar-btn"><span class="ico"></span>音频<span class="kbd">^A</span></button>
        <button class="topbar-btn resolve-cta"><span class="ico"></span>解题<span class="kbd">^Enter</span></button>
        <button class="topbar-btn"><span class="ico"></span>显示/隐藏<span class="kbd">^M</span></button>
      </div>

      <!-- Right group -->
      <div class="topbar-side topbar-side-right">
        <div class="topbar-status-area">
          ${statusContent}
        </div>
        <div class="topbar-right-actions">
          <button class="topbar-btn"><span class="ico"></span></button>
        </div>
      </div>
    </div>
  </div>
</body>
</html>`;
}

// ─── Tests ──────────────────────────────────────────────────────────────────

test.describe('TopBar status area — all messages must display without overflow', () => {
  for (const msg of ALL_MESSAGES) {
    test(`[${msg.kind}] "${msg.text}"  (${msg.source})`, async ({ page }) => {
      await page.setViewportSize({ width: 780, height: 200 });
      await page.setContent(buildPage(msg));

      const el = page.locator('#target');
      await expect(el).toBeVisible();

      // Core assertion: scrollWidth <= clientWidth means no text is clipped
      const { scrollW, clientW, text } = await el.evaluate((e) => ({
        scrollW: e.scrollWidth,
        clientW: e.clientWidth,
        text: e.textContent?.trim() ?? '',
      }));

      expect(
        scrollW <= clientW,
        `OVERFLOW detected for "${msg.text}"\n` +
        `  scrollWidth=${scrollW}px  clientWidth=${clientW}px  delta=${scrollW - clientW}px\n` +
        `  Rendered text: "${text}"\n` +
        `  The message is ${scrollW - clientW}px wider than the available space.`,
      ).toBe(true);
    });
  }
});

test.describe('TopBar status area — layout integrity', () => {
  test('status-area renders with non-zero width', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 200 });
    await page.setContent(buildPage(ALL_MESSAGES[0]));

    const width = await page.locator('.topbar-status-area').evaluate(
      (e) => e.getBoundingClientRect().width,
    );
    // Grid layout sizes status-area to its content; just verify it renders.
    expect(width).toBeGreaterThan(0);
  });

  test('right-actions (settings) does not overlap status-area', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 200 });
    // Use the longest message to stress-test overlap
    const longest = ALL_MESSAGES.reduce((a, b) => a.text.length > b.text.length ? a : b);
    await page.setContent(buildPage(longest));

    const statusRect = await page.locator('.topbar-status-area').evaluate(
      (e) => { const r = e.getBoundingClientRect(); return { right: r.right }; },
    );
    const rightRect = await page.locator('.topbar-right-actions').evaluate(
      (e) => { const r = e.getBoundingClientRect(); return { left: r.left }; },
    );

    expect(
      statusRect.right <= rightRect.left + 1, // 1px tolerance for sub-pixel rounding
      `Status area right edge (${statusRect.right}px) overlaps ` +
      `right-actions left edge (${rightRect.left}px)`,
    ).toBe(true);
  });

  test('topbar does not exceed 780px window width', async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 200 });
    const longest = ALL_MESSAGES.reduce((a, b) => a.text.length > b.text.length ? a : b);
    await page.setContent(buildPage(longest));

    const topbarWidth = await page.locator('.topbar').evaluate(
      (e) => e.getBoundingClientRect().width,
    );
    // 780px viewport - 4px parent padding = 776px max
    expect(topbarWidth).toBeLessThanOrEqual(776);
  });
});
