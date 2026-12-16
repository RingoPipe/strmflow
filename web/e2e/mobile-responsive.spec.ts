import { expect, test } from '@playwright/test';
import { installMockApi } from './fixtures';

const MOBILE_VIEWPORTS = [
  { name: 'iPhone SE 320px', width: 320, height: 568, theme: 'fog-light' },
  { name: 'Android Via 360px', width: 360, height: 740, theme: 'mist-light' },
  { name: 'iPhone mini 375px', width: 375, height: 667, theme: 'carbon-dark' },
  { name: 'iPhone 15 390px', width: 390, height: 844, theme: 'carbon-dark' },
  { name: 'Pro Max 430px', width: 430, height: 932, theme: 'soft-graphite' },
];

const CORE_MODULES = [
  '仪表盘',
  '账号授权',
  '网盘与目录树',
  '文件管理',
  '同步任务',
  '工作流编排',
  '执行记录',
  '挂载与缓存',
  '媒体服务器',
  '消息与 Webhook',
  '系统设置',
  '运行日志',
];

for (const vp of MOBILE_VIEWPORTS) {
  test(`mobile layout integrity on ${vp.name}`, async ({ page }) => {
    await page.setViewportSize({ width: vp.width, height: vp.height });
    await page.addInitScript((theme) => {
      localStorage.setItem('strmflow_theme', theme);
    }, vp.theme);

    await installMockApi(page, {
      authEnabled: true,
      approvals: [
        {
          id: 'ap-1',
          task_id: 'task-1',
          task_name: '国漫连载',
          created_at: '2026-12-15T11:00:00Z',
          reason: '删除超过阈值',
          delete_strm_paths: ['/strm/a.strm'],
          delete_folder_paths: [],
        },
      ],
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    for (const label of CORE_MODULES) {
      if (label !== '仪表盘') {
        await page.getByRole('button', { name: '打开导航菜单' }).click();
        const drawer = page.locator('#mobile-nav-drawer');
        await expect(drawer).toBeVisible();
        await drawer
          .getByRole('button', {
            name: new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`),
          })
          .first()
          .click();
      }

      const metrics = await page.evaluate(() => {
        const vw = window.innerWidth;
        const docSW = document.documentElement.scrollWidth;
        const main = document.getElementById('main-content');
        const mainSW = main ? main.scrollWidth : 0;
        const mainCW = main ? main.clientWidth : 0;
        const h1 = document.querySelector('header h1');
        const h1Rect = h1 ? h1.getBoundingClientRect() : null;
        const header = document.querySelector('header');
        const headerRect = header ? header.getBoundingClientRect() : null;
        const headerButtons = Array.from(document.querySelectorAll('header button')).filter((b) => {
          const r = b.getBoundingClientRect();
          return r.width > 0 && r.height > 0;
        });
        const h1OverlapsBtn = h1Rect
          ? headerButtons.some((b) => {
              const br = b.getBoundingClientRect();
              return br.left < h1Rect.right - 1 && br.right > h1Rect.left + 1;
            })
          : false;
        const tinyInputs = Array.from(
          document.querySelectorAll(
            'input:not([type=checkbox]):not([type=radio]), select, textarea'
          )
        )
          .filter((el) => {
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0;
          })
          .map((el) => ({
            tag: el.tagName,
            fontSize: parseFloat(getComputedStyle(el).fontSize || '16'),
            label: el.getAttribute('aria-label') || el.getAttribute('placeholder') || '',
          }))
          .filter((item) => item.fontSize < 15.5);

        return {
          vw,
          docSW,
          mainSW,
          mainCW,
          h1Width: h1Rect ? Math.round(h1Rect.width) : 0,
          headerRight: headerRect ? Math.round(headerRect.right) : 0,
          h1OverlapsBtn,
          tinyInputs,
        };
      });

      expect(metrics.docSW, `${vp.name} ${label} docSW`).toBeLessThanOrEqual(metrics.vw + 1);
      expect(metrics.mainSW, `${vp.name} ${label} mainSW`).toBeLessThanOrEqual(metrics.mainCW + 2);
      expect(metrics.h1Width, `${vp.name} ${label} header title width`).toBeGreaterThanOrEqual(36);
      expect(metrics.h1OverlapsBtn, `${vp.name} ${label} header overlap`).toBe(false);
      expect(metrics.tinyInputs, `${vp.name} ${label} iOS zoom inputs`).toEqual([]);
    }
  });
}
