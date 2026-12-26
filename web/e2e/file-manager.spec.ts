import { expect, test } from '@playwright/test';
import { buildMockFmEntry, fulfillJson, installMockApi, navigateDesktopModule } from './fixtures';

test.describe('Virtualized FilePaneTable in real Chromium', () => {
  test('measures real row heights, scrolls virtualized rows, sorts by size, and supports range selection', async ({
    page,
  }) => {
    const entries = [
      {
        id: '/data/strm/00-Archive',
        name: '00-Archive',
        path: '/data/strm/00-Archive',
        parent_id: '/data/strm',
        is_dir: true,
        size: 0,
        modified_time: 1700000000,
        ext: '',
        media_kind: 'dir',
      },
      ...Array.from({ length: 120 }, (_, i) => {
        const num = String(i + 1).padStart(3, '0');
        return {
          id: `/data/strm/Movie-${num}.mkv`,
          name: `Movie-${num}.mkv`,
          path: `/data/strm/Movie-${num}.mkv`,
          parent_id: '/data/strm',
          is_dir: false,
          size: (i + 1) * 1024 * 1024,
          modified_time: 1700000000 + i * 60,
          ext: '.mkv',
          media_kind: 'video',
        };
      }),
    ];

    await installMockApi(page, {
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
            entries,
          });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await navigateDesktopModule(page, '文件管理');
    await expect(page.getByRole('heading', { level: 1, name: '文件管理' })).toBeVisible();

    const firstRow = page.locator('tbody tr[data-index="0"]');
    await expect(firstRow).toBeVisible();
    await expect(firstRow).toContainText('00-Archive');

    // Verify real ResizeObserver geometry (non-zero row height) and virtual windowing (< 121 rows)
    await expect
      .poll(async () => (await firstRow.boundingBox())?.height ?? 0)
      .toBeGreaterThanOrEqual(24);

    await expect.poll(() => page.locator('tbody tr[data-index]').count()).toBeGreaterThan(5);
    await expect
      .poll(() => page.locator('tbody tr[data-index]').count())
      .toBeLessThan(entries.length);

    // Scroll container to reveal later virtualized rows
    const scrollBox = page.locator('table').locator('..');
    await scrollBox.evaluate((el) => {
      el.scrollTop = 2800;
    });
    await expect(page.getByText('Movie-070.mkv')).toBeVisible();

    // Sort by size (descending): largest file Movie-120.mkv appears right after the folder
    await page.getByRole('button', { name: '大小' }).click();
    const secondRowAfterSort = page.locator('tbody tr[data-index="1"]');
    await expect(secondRowAfterSort).toContainText('Movie-120.mkv');

    // Click row 1 then Shift+click row 3 -> 3 items selected and FloatingActionDock visible
    await secondRowAfterSort.click();
    await page.locator('tbody tr[data-index="3"]').click({ modifiers: ['Shift'] });
    await expect(page.locator('tbody tr input[type="checkbox"]:checked')).toHaveCount(3);
    const selectionDock = page.getByRole('region', { name: '已选文件批量操作' });
    await expect(selectionDock).toBeVisible();
    await expect(selectionDock).toContainText('3');
  });
});

test.describe('File manager mutation workflows', () => {
  test('supports folder creation, rename, delete confirmation, and permission/API error handling', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let entries = [
      buildMockFmEntry('Movies', { is_dir: true }),
      buildMockFmEntry('Dune.strm'),
      buildMockFmEntry('Protected.strm'),
    ];
    let failMkdir = false;
    let failDelete = false;
    let failList = false;

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/fm/media' && method === 'GET') {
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
            {
              id: 'local:/readonly/archive',
              medium: 'local',
              group: 'local',
              drive_id: '',
              label: '只读归档盘',
              subtitle: '/readonly/archive',
              root_path: '/readonly/archive',
              read_only: true,
              removable: false,
              exists: true,
            },
          ]);
          return true;
        }
        if (pathname === '/api/fm/list' && method === 'GET') {
          if (failList) {
            await fulfillJson(route, { error: '读取目录列表失败：IO 超时' }, 500);
            return true;
          }
          const url = new URL(route.request().url());
          const reqPath = url.searchParams.get('path') ?? '/data/strm';
          if (reqPath.startsWith('/readonly')) {
            await fulfillJson(route, {
              medium: 'local',
              drive_id: '',
              current_path: '/readonly/archive',
              current_id: '/readonly/archive',
              read_only: true,
              live: false,
              breadcrumbs: [
                { id: '/readonly/archive', name: 'archive', path: '/readonly/archive' },
              ],
              entries: [buildMockFmEntry('ArchiveNote.strm', { parent_id: '/readonly/archive' })],
            });
            return true;
          }
          await fulfillJson(route, {
            medium: 'local',
            drive_id: '',
            current_path: '/data/strm',
            current_id: '/data/strm',
            read_only: false,
            live: false,
            breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
            entries,
          });
          return true;
        }
        if (pathname === '/api/fm/mkdir' && method === 'POST') {
          if (failMkdir) {
            await fulfillJson(route, { error: '权限不足：目标目录不可写' }, 403);
            return true;
          }
          const payload = route.request().postDataJSON() as { name: string };
          const created = buildMockFmEntry(payload.name, { is_dir: true });
          entries = [created, ...entries];
          await fulfillJson(route, created);
          return true;
        }
        if (pathname === '/api/fm/rename' && method === 'POST') {
          const payload = route.request().postDataJSON() as { item_id: string; new_name: string };
          entries = entries.map((item) => {
            if (item.id !== payload.item_id) return item;
            const nextPath = `${item.parent_id}/${payload.new_name}`;
            return {
              ...item,
              id: nextPath,
              path: nextPath,
              name: payload.new_name,
            };
          });
          await fulfillJson(route, { ok: true });
          return true;
        }
        if (pathname === '/api/fm/delete' && method === 'POST') {
          if (failDelete) {
            await fulfillJson(route, { error: '拒绝删除：文件被只读策略保护' }, 403);
            return true;
          }
          const payload = route.request().postDataJSON() as { item_ids: string[] };
          const toDelete = new Set(payload.item_ids);
          entries = entries.filter((item) => !toDelete.has(item.id));
          await fulfillJson(route, { ok: true, affected: payload.item_ids.length });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    await navigateDesktopModule(page, '文件管理');
    await expect(page.getByRole('heading', { level: 1, name: '文件管理' })).toBeVisible();

    const tbody = page.locator('tbody');
    await expect(tbody.getByText('Dune.strm')).toBeVisible();

    // Folder creation succeeds and updates listing
    await page.getByRole('button', { name: '新建文件夹' }).click();
    const mkdirDialog = page.getByRole('dialog', { name: '新建文件夹' });
    await expect(mkdirDialog).toBeVisible();
    await mkdirDialog.getByLabel(/文件夹名称/).fill('Sci-Fi');
    await mkdirDialog.getByRole('button', { name: '创建' }).click();
    await expect(mkdirDialog).toHaveCount(0);
    await expect(tbody.getByText('Sci-Fi')).toBeVisible();

    // Folder creation permission error surfaces inside modal without mutating list
    failMkdir = true;
    await page.getByRole('button', { name: '新建文件夹' }).click();
    const errMkdirDialog = page.getByRole('dialog', { name: '新建文件夹' });
    const mkdirInput = errMkdirDialog.getByLabel(/文件夹名称/);
    await mkdirInput.fill('ForbiddenDir');
    await errMkdirDialog.getByRole('button', { name: '创建' }).click();
    await expect(errMkdirDialog).toContainText('权限不足：目标目录不可写');
    await mkdirInput.fill('');
    await errMkdirDialog.getByRole('button', { name: '取消' }).click();
    await expect(errMkdirDialog).toHaveCount(0);
    await expect(tbody.getByText('ForbiddenDir')).toHaveCount(0);
    failMkdir = false;

    // Escape dismisses rename dialog without mutating entries
    await page.getByRole('button', { name: '重命名 Dune.strm' }).click();
    const escapedRenameDialog = page.getByRole('dialog', { name: '重命名' });
    await expect(escapedRenameDialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(escapedRenameDialog).toHaveCount(0);
    await expect(tbody.getByText('Dune.strm')).toBeVisible();

    // Single item rename updates entry name in place
    await page.getByRole('button', { name: '重命名 Dune.strm' }).click();
    const renameDialog = page.getByRole('dialog', { name: '重命名' });
    await expect(renameDialog).toBeVisible();
    const renameInput = renameDialog.getByLabel(/新名称/);
    await renameInput.fill('Dune-4K.strm');
    await renameDialog.getByRole('button', { name: '确定' }).click();
    await expect(renameDialog).toHaveCount(0);
    await expect(tbody.getByText('Dune-4K.strm')).toBeVisible();
    await expect(tbody.getByText('Dune.strm')).toHaveCount(0);

    // Delete confirmation: cancel keeps file, confirm removes file
    await page.getByRole('button', { name: '删除 Dune-4K.strm' }).click();
    const cancelDeleteDialog = page.getByRole('dialog');
    await expect(cancelDeleteDialog).toContainText('Dune-4K.strm');
    await cancelDeleteDialog.getByRole('button', { name: '取消' }).click();
    await expect(tbody.getByText('Dune-4K.strm')).toBeVisible();

    await page.getByRole('button', { name: '删除 Dune-4K.strm' }).click();
    await page.getByRole('dialog').getByRole('button', { name: '确认删除' }).click();
    await expect(tbody.getByText('Dune-4K.strm')).toHaveCount(0);

    // Delete permission error shows toast alert and preserves entry
    failDelete = true;
    await page.getByRole('button', { name: '删除 Protected.strm' }).click();
    await page.getByRole('dialog').getByRole('button', { name: '确认删除' }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText(
      '拒绝删除：文件被只读策略保护'
    );
    await expect(tbody.getByText('Protected.strm')).toBeVisible();
    failDelete = false;

    // Switching to read-only storage medium hides mutation actions
    await page.getByLabel('选择网盘或目录').selectOption('local:/readonly/archive');
    await expect(tbody.getByText('ArchiveNote.strm')).toBeVisible();
    await expect(page.getByRole('button', { name: '新建文件夹' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: '重命名 ArchiveNote.strm' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: '删除 ArchiveNote.strm' })).toHaveCount(0);

    // Listing error on medium switch surfaces alert feedback without crashing
    failList = true;
    await page.getByLabel('选择网盘或目录').selectOption('local:/data/strm');
    await expect(
      page.getByRole('alert').filter({ hasText: '读取目录列表失败：IO 超时' })
    ).toBeVisible();
    failList = false;

    expect(pageErrors).toEqual([]);
  });
});
