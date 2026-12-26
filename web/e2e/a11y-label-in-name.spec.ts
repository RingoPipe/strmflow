import { createRequire } from 'node:module';
import { expect, test, type Page } from '@playwright/test';
import { fulfillJson, installMockApi, navigateDesktopModule } from './fixtures';

const require = createRequire(import.meta.url);
const axePath = require.resolve('axe-core/axe.min.js');

interface AxeViolation {
  id: string;
  impact?: string;
  nodes: Array<{ html: string; failureSummary?: string }>;
}

async function expectNoLabelNameMismatch(page: Page) {
  await page.addScriptTag({ path: axePath });
  const violations = await page.evaluate(async () => {
    const axeGlobal = (
      window as unknown as {
        axe: {
          run: (
            context: Document,
            options: { runOnly: { type: 'rule'; values: string[] } }
          ) => Promise<{ violations: AxeViolation[] }>;
        };
      }
    ).axe;
    const results = await axeGlobal.run(document, {
      runOnly: { type: 'rule', values: ['label-content-name-mismatch'] },
    });
    return results.violations;
  });
  expect(violations).toEqual([]);
}

const MOCK_APPROVALS = [
  {
    id: 'apr-a11y-1',
    task_id: 'task-1',
    task_name: 'Anime Sync',
    created_at: '2026-12-21T08:00:00Z',
    reason: '净删除数量超过熔断阈值',
    delete_strm_paths: ['/strm/a.strm'],
    delete_folder_paths: [],
  },
  {
    id: 'apr-a11y-2',
    task_id: 'task-2',
    task_name: 'Movie Sync',
    created_at: '2026-12-21T08:05:00Z',
    reason: '净删除数量超过熔断阈值',
    delete_strm_paths: ['/strm/b.strm'],
    delete_folder_paths: [],
  },
];

test.describe('WCAG 2.2 SC 2.5.3 label-content-name-mismatch regression guard', () => {
  test('shell header passes in light and dark themes with pending approvals visible', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    await installMockApi(page, { approvals: MOCK_APPROVALS });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    const approvalsBtn = page.getByRole('button', { name: /^待办审批\s+2$/ });
    await expect(approvalsBtn).toBeVisible();
    await expect(approvalsBtn).not.toHaveAttribute('aria-label');

    const toDarkBtn = page.getByRole('button', { name: /^切深色\s*主题$/ });
    await expect(toDarkBtn).toBeVisible();
    await expect(toDarkBtn).not.toHaveAttribute('aria-label');

    await expectNoLabelNameMismatch(page);

    // Activate theme switch via keyboard Enter and verify accessible name updates cleanly.
    await toDarkBtn.focus();
    await expect(toDarkBtn).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.locator('html')).toHaveClass(/dark/);
    const toLightBtn = page.getByRole('button', { name: /^切浅色\s*主题$/ });
    await expect(toLightBtn).toBeVisible();
    await expect(toLightBtn).not.toHaveAttribute('aria-label');

    await expectNoLabelNameMismatch(page);

    // Open pending approvals dialog via keyboard, verify axe check inside dialog, and restore focus on Escape.
    await approvalsBtn.focus();
    await expect(approvalsBtn).toBeFocused();
    await page.keyboard.press('Enter');
    const approvalsDialog = page.getByRole('dialog');
    await expect(approvalsDialog).toBeVisible();
    await expectNoLabelNameMismatch(page);
    await page.keyboard.press('Escape');
    await expect(approvalsDialog).toHaveCount(0);
    await expect(approvalsBtn).toBeFocused();

    expect(pageErrors).toEqual([]);
  });

  test('Telegram template studio spoiler tool and batch rename token chips pass axe label-in-name check', async ({
    page,
  }) => {
    await installMockApi(page, {
      approvals: MOCK_APPROVALS,
      customHandler: async (route, _method, pathname) => {
        if (pathname === '/api/fm/media') {
          await fulfillJson(route, [
            {
              id: 'local:/data/strm',
              medium: 'local',
              group: 'local',
              drive_id: '',
              label: 'STRM 输出',
              subtitle: '/data/strm',
              root_path: '/data/strm',
              read_only: false,
              removable: false,
              exists: true,
            },
          ]);
          return true;
        }
        if (pathname === '/api/fm/list') {
          await fulfillJson(route, {
            medium: 'local',
            drive_id: '',
            current_path: '/data/strm',
            current_id: '/data/strm',
            read_only: false,
            live: false,
            breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
            entries: [
              {
                id: '/data/strm/Frieren.S01E05.mkv',
                name: 'Frieren.S01E05.mkv',
                path: '/data/strm/Frieren.S01E05.mkv',
                parent_id: '/data/strm',
                is_dir: false,
                size: 1048576,
                modified_time: 1700000000,
                ext: '.mkv',
                media_kind: 'video',
              },
            ],
          });
          return true;
        }
        if (pathname === '/api/telegram/template/validate') {
          await fulfillJson(route, {
            valid: true,
            standard_errors: [],
            rich_errors: [],
            warnings: [],
            previews: [],
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: '仪表盘' })).toBeVisible();

    await navigateDesktopModule(page, '消息与 Webhook');
    await expect(page.getByRole('heading', { level: 1, name: '消息与 Webhook' })).toBeVisible();
    await page.getByRole('button', { name: '打开模板工作台' }).click();

    const studioDialog = page.getByRole('dialog', { name: '通知模板工作台' });
    await expect(studioDialog).toBeVisible();
    const spoilerBtn = studioDialog.getByRole('button', {
      name: '隐藏防剧透遮罩 <tg-spoiler>...</tg-spoiler>',
    });
    await expect(spoilerBtn).toBeVisible();
    await expect(spoilerBtn).toHaveText('隐');
    await expectNoLabelNameMismatch(page);

    await page.keyboard.press('Escape');
    await expect(studioDialog).toHaveCount(0);

    await navigateDesktopModule(page, '文件管理');
    await expect(page.getByRole('heading', { level: 1, name: '文件管理' })).toBeVisible();

    const fileRow = page.locator('tbody tr[data-index="0"]');
    await expect(fileRow).toBeVisible();
    await fileRow.click({ button: 'right' });
    await page.getByRole('menuitem', { name: /批量重命名/ }).click();

    const renameDialog = page.getByRole('dialog', { name: /批量重命名/ });
    await expect(renameDialog).toBeVisible();
    await renameDialog.getByRole('tab', { name: '积木模板' }).click();

    await renameDialog.getByRole('button', { name: /插入变量/ }).click();
    await renameDialog.getByRole('button', { name: /季号/ }).click();
    await renameDialog.getByRole('button', { name: /插入变量/ }).click();
    await renameDialog.getByRole('button', { name: /集数/ }).click();

    await expect(
      renameDialog.getByRole('button', { name: /^变量积木：\s*S\s+季号\s*（可选）$/ })
    ).toBeVisible();
    await expect(
      renameDialog.getByRole('button', { name: /^变量积木：\s*E\s+集数\s*（可选）$/ })
    ).toBeVisible();
    await expectNoLabelNameMismatch(page);
  });
});
