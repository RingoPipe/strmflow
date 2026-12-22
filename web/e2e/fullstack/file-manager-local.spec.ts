import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from './fixtures';

test.describe('Full-stack File Manager local workspace operations and confinement', () => {
  test('browses local root, creates folder, renames, deletes on disk, and enforces root confinement', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    // Seed local files inside the allowed STRM workspace directory.
    const seededArchiveDir = path.join(liveEnv.strmDir, 'Archive');
    const seededFile = path.join(liveEnv.strmDir, 'Dune.strm');
    fs.mkdirSync(seededArchiveDir, { recursive: true });
    fs.writeFileSync(seededFile, '/media/Movies/Dune.mkv\n', 'utf8');

    // Register the allowed local directory as a File Manager root.
    const addRootResp = await api.post('/api/fm/roots', {
      name: 'Local E2E Root',
      path: liveEnv.strmDir,
    });
    expect(addRootResp.status()).toBe(200);

    // Confinement: registering a root outside --allowed-local-roots must be rejected.
    const parentTempDir = path.dirname(liveEnv.strmDir);
    const forbiddenRootResp = await api.post('/api/fm/roots', {
      name: 'Escaped Root',
      path: parentTempDir,
    });
    expect(forbiddenRootResp.status()).toBe(403);
    const forbiddenRootBody = (await forbiddenRootResp.json()) as { error?: string };
    expect(forbiddenRootBody.error).toContain('访问被拒绝');

    await page.reload();
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '文件管理' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '文件管理' })).toBeVisible();

    const tbody = page.locator('tbody');
    await expect(tbody.getByText('Archive')).toBeVisible({ timeout: 15_000 });
    await expect(tbody.getByText('Dune.strm')).toBeVisible();

    // Create a new folder via UI and verify real filesystem creation.
    await page.getByRole('button', { name: '新建文件夹' }).click();
    const mkdirDialog = page.getByRole('dialog', { name: '新建文件夹' });
    await expect(mkdirDialog).toBeVisible();
    await mkdirDialog.getByLabel(/文件夹名称/).fill('Sci-Fi');
    const mkdirRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/fm/mkdir') && res.request().method() === 'POST'
    );
    await mkdirDialog.getByRole('button', { name: '创建' }).click();
    const mkdirResp = await mkdirRespPromise;
    expect(mkdirResp.status()).toBe(200);
    await expect(mkdirDialog).toHaveCount(0);
    await expect(tbody.getByText('Sci-Fi')).toBeVisible();
    expect(fs.existsSync(path.join(liveEnv.strmDir, 'Sci-Fi'))).toBe(true);

    // Path traversal folder name in UI is rejected by live Rust validation.
    await page.getByRole('button', { name: '新建文件夹' }).click();
    const invalidMkdirDialog = page.getByRole('dialog', { name: '新建文件夹' });
    const mkdirInput = invalidMkdirDialog.getByLabel(/文件夹名称/);
    await mkdirInput.fill('../escaped-dir');
    const invalidMkdirPromise = page.waitForResponse(
      (res) => res.url().includes('/api/fm/mkdir') && res.request().method() === 'POST'
    );
    await invalidMkdirDialog.getByRole('button', { name: '创建' }).click();
    const invalidMkdirResp = await invalidMkdirPromise;
    expect(invalidMkdirResp.status()).toBeGreaterThanOrEqual(400);
    await expect(invalidMkdirDialog).toContainText('不合法');
    await mkdirInput.fill('');
    await invalidMkdirDialog.getByRole('button', { name: '取消' }).click();
    await expect(invalidMkdirDialog).toHaveCount(0);
    expect(fs.existsSync(path.join(parentTempDir, 'escaped-dir'))).toBe(false);

    // Rename Dune.strm -> Dune-4K.strm via UI and verify on disk.
    await page.getByRole('button', { name: '重命名 Dune.strm' }).click();
    const renameDialog = page.getByRole('dialog', { name: '重命名' });
    await expect(renameDialog).toBeVisible();
    await renameDialog.getByLabel(/新名称/).fill('Dune-4K.strm');
    const renameRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/fm/rename') && res.request().method() === 'POST'
    );
    await renameDialog.getByRole('button', { name: '确定' }).click();
    const renameResp = await renameRespPromise;
    expect(renameResp.status()).toBe(200);
    await expect(renameDialog).toHaveCount(0);
    await expect(tbody.getByText('Dune-4K.strm')).toBeVisible();
    await expect(tbody.getByText('Dune.strm')).toHaveCount(0);
    expect(fs.existsSync(path.join(liveEnv.strmDir, 'Dune-4K.strm'))).toBe(true);
    expect(fs.existsSync(seededFile)).toBe(false);

    // Delete Dune-4K.strm via UI confirmation dialog and verify removal on disk.
    await page.getByRole('button', { name: '删除 Dune-4K.strm' }).click();
    const deleteDialog = page.getByRole('dialog');
    await expect(deleteDialog).toContainText('Dune-4K.strm');
    const deleteRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/fm/delete') && res.request().method() === 'POST'
    );
    await deleteDialog.getByRole('button', { name: '确认删除' }).click();
    const deleteResp = await deleteRespPromise;
    expect(deleteResp.status()).toBe(200);
    await expect(tbody.getByText('Dune-4K.strm')).toHaveCount(0);
    expect(fs.existsSync(path.join(liveEnv.strmDir, 'Dune-4K.strm'))).toBe(false);

    // Direct API confinement checks for out-of-root listing and folder creation.
    const listOutsideResp = await api.get(
      `/api/fm/list?medium=local&path=${encodeURIComponent(parentTempDir)}`
    );
    expect(listOutsideResp.status()).toBe(403);

    const mkdirOutsideResp = await api.post('/api/fm/mkdir', {
      medium: 'local',
      parent_path: parentTempDir,
      name: 'BlockedOutside',
    });
    expect(mkdirOutsideResp.status()).toBe(403);
    expect(fs.existsSync(path.join(parentTempDir, 'BlockedOutside'))).toBe(false);

    expect(pageErrors).toEqual([]);
  });
});
