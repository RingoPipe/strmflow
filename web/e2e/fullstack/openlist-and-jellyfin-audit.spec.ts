import fs from 'node:fs';
import path from 'node:path';
import { expect, navigateDesktopModule, test } from './fixtures';

test.describe('Full-stack OpenList provider and Jellyfin STRM audit workbench', () => {
  test('tests OpenList connection, saves drive, pulls directory tree, and browses indexed files', async ({
    authenticatedPage: page,
    liveEnv,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    liveEnv.stub.setOpenListTree(
      {
        '/': [{ name: 'Movies', is_dir: true }],
        '/Movies': [{ name: 'Interstellar.2014.mkv', is_dir: false, size: 1024 * 1024 * 64 }],
      },
      { version: 'v3.42.0', requiredToken: 'stub-openlist-token' }
    );

    await navigateDesktopModule(page, /网盘与目录树/);
    await expect(page.getByRole('heading', { level: 1, name: '网盘与目录树' })).toBeVisible();

    await page.getByRole('button', { name: /添加网盘/ }).click();
    const addDialog = page.getByRole('dialog', { name: '手动添加网盘' });
    await expect(addDialog).toBeVisible();

    await addDialog.getByRole('combobox', { name: /网盘来源/ }).selectOption('open_list');
    await addDialog.getByRole('textbox', { name: /OpenList 服务地址/ }).fill(liveEnv.stub.baseUrl);
    await addDialog.getByLabel('API Token', { exact: true }).fill('wrong-token');

    await addDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(addDialog.getByRole('alert').filter({ hasText: /认证失败|token/i })).toBeVisible();

    await addDialog.getByLabel('API Token', { exact: true }).fill('stub-openlist-token');
    await addDialog.getByRole('button', { name: '测试 OpenList 连接' }).click();
    await expect(addDialog.getByRole('status')).toContainText('v3.42.0');

    await addDialog.getByRole('textbox', { name: /显示名称/ }).fill('Stub OpenList');
    await addDialog.getByRole('textbox', { name: /自定义 Drive ID/ }).fill('ol-fullstack-1');
    await addDialog.getByRole('button', { name: '确定' }).click();
    await expect(addDialog).toHaveCount(0);

    const row = page.locator('tbody tr', { hasText: 'Stub OpenList' });
    await expect(row).toBeVisible();
    await expect(row).toContainText('OpenList');

    // Trigger real full tree pull against the OpenList stub and wait for indexed nodes.
    await row.getByRole('button', { name: '全量' }).click();
    const pullDialog = page.getByRole('dialog', { name: '全量拉取目录树' });
    await expect(pullDialog).toBeVisible();
    await pullDialog.getByRole('button', { name: '确认拉取' }).click();
    await expect(pullDialog).toHaveCount(0);

    await expect(page.getByText('已索引 2 节点')).toBeVisible({ timeout: 15_000 });
    await expect(row.getByRole('button', { name: '全量' })).toBeEnabled({ timeout: 15_000 });

    // Browse the indexed OpenList directory tree.
    await page.getByRole('button', { name: '更多网盘操作：Stub OpenList' }).click();
    await page.getByRole('menuitem', { name: '浏览目录树' }).click();
    await expect(page.getByText('Movies', { exact: true })).toBeVisible();
    await page.getByText('Movies', { exact: true }).click();
    await expect(page.getByText('Interstellar.2014.mkv', { exact: true })).toBeVisible();

    expect(pageErrors).toEqual([]);
  });

  test('configures Jellyfin server without /emby prefix, runs real STRM audit, and prunes invalid local STRM', async ({
    authenticatedPage: page,
    liveEnv,
    api,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    // Seed real local STRM files on disk under liveEnv.strmDir.
    const moviesDir = path.join(liveEnv.strmDir, 'Movies');
    fs.mkdirSync(moviesDir, { recursive: true });
    const indexedStrm = path.join(moviesDir, 'Indexed.strm');
    const unindexedStrm = path.join(moviesDir, 'Unindexed.strm');
    const emptyStrm = path.join(moviesDir, 'Empty.strm');

    fs.writeFileSync(indexedStrm, `${liveEnv.stub.baseUrl}/probe/ok\n`, 'utf8');
    fs.writeFileSync(unindexedStrm, `${liveEnv.stub.baseUrl}/probe/dead\n`, 'utf8');
    fs.writeFileSync(emptyStrm, '', 'utf8');

    liveEnv.stub.setProbeStatus('/probe/ok', 200);
    liveEnv.stub.setProbeStatus('/probe/dead', 404);
    liveEnv.stub.setEmbyVirtualFolders(['/jf/strm']);
    liveEnv.stub.setEmbyItems([
      { Id: 'jf-item-1', Name: 'Indexed Movie', Path: '/jf/strm/Movies/Indexed.strm' },
      { Id: 'jf-ghost-1', Name: 'Ghost Movie', Path: '/jf/strm/Movies/Ghost.strm' },
    ]);

    // Configure strm_defaults.default_strm_output_root so audit scans liveEnv.strmDir.
    const cfgResp = await api.get('/api/config');
    expect(cfgResp.status()).toBe(200);
    const cfg = (await cfgResp.json()) as Record<string, unknown>;
    const strmDefaults = (cfg.strm_defaults as Record<string, unknown>) || {};
    const putCfg = await api.put('/api/config', {
      ...cfg,
      strm_defaults: {
        ...strmDefaults,
        default_strm_output_root: liveEnv.strmDir,
      },
    });
    expect(putCfg.status()).toBe(200);

    await page.reload();
    await navigateDesktopModule(page, '媒体服务器');
    await expect(page.getByRole('heading', { level: 1, name: '媒体服务器' })).toBeVisible();

    // Register Jellyfin server via UI with /jellyfin reverse-proxy subpath.
    await page.getByRole('button', { name: '添加服务器' }).click();
    const modal = page.getByRole('dialog', { name: '添加 Emby 服务器' });
    await expect(modal).toBeVisible();
    await modal.getByRole('combobox', { name: '服务器类型' }).selectOption('jellyfin');

    const jfModal = page.getByRole('dialog', { name: '添加 Jellyfin 服务器' });
    await expect(jfModal).toBeVisible();
    await jfModal.getByRole('textbox', { name: /名称/ }).fill('Local Stub Jellyfin');
    await jfModal
      .getByRole('textbox', { name: /内网地址/ })
      .fill(`${liveEnv.stub.baseUrl}/jellyfin`);
    await jfModal.getByPlaceholder('请输入 Jellyfin API Key').fill('stub-jf-token');
    await expect(jfModal.getByRole('switch', { name: '神医单集外挂字幕' })).toBeDisabled();
    await jfModal.getByRole('button', { name: '添加前缀映射' }).click();
    await jfModal.getByPlaceholder('本地 STRM 目录').fill(liveEnv.strmDir);
    await jfModal.getByPlaceholder('Emby 容器目录').fill('/jf/strm');

    const testConnPromise = page.waitForResponse(
      (res) => res.url().includes('/api/emby/test') && res.request().method() === 'POST'
    );
    await jfModal.getByRole('button', { name: '测试连接并获取媒体库' }).click();
    expect((await testConnPromise).status()).toBe(200);

    // Verify Jellyfin adapter called /jellyfin/System/Info (preserving subpath, no /emby prefix).
    expect(
      liveEnv.stub.requests.some(
        (r) => r.method === 'GET' && r.pathname === '/jellyfin/System/Info'
      )
    ).toBe(true);
    expect(liveEnv.stub.requests.some((r) => r.pathname.includes('/emby/System/Info'))).toBe(false);

    await jfModal.getByRole('button', { name: '保存' }).click();
    await expect(jfModal).toHaveCount(0);
    await expect(page.getByText('Local Stub Jellyfin')).toBeVisible();

    // Run real STRM audit against the Jellyfin stub and local disk.
    await page.getByRole('tab', { name: '媒体库体检' }).click();
    const auditRespPromise = page.waitForResponse((res) =>
      /\/api\/emby\/[^/]+\/audit$/.test(new URL(res.url()).pathname)
    );
    await page.getByRole('button', { name: '开始媒体库体检' }).click();
    expect((await auditRespPromise).status()).toBe(200);

    // Verify unindexed local STRM, ghost server item, 302 dead link, and invalid STRM.
    await expect(page.getByText(unindexedStrm)).toBeVisible();

    await page.getByRole('tab', { name: /服务端幽灵条目/ }).click();
    await expect(page.getByText('Ghost Movie')).toBeVisible();

    await page.getByRole('tab', { name: /302 死链抽检/ }).click();
    await expect(page.getByText(`${liveEnv.stub.baseUrl}/probe/dead`)).toBeVisible();

    await page.getByRole('tab', { name: /无效 STRM 文件/ }).click();
    await expect(page.getByText(emptyStrm)).toBeVisible();

    // Prune the invalid local STRM file from disk via UI and verify deletion on filesystem.
    await page.getByRole('button', { name: '清理无效 STRM' }).click();
    const pruneDialog = page.getByRole('dialog', { name: '清理无效 STRM 文件' });
    await expect(pruneDialog).toBeVisible();
    await pruneDialog.getByRole('button', { name: '确认清理' }).click();
    await expect(page.getByText('未发现内容为空或格式无效的 .strm 文件')).toBeVisible();
    expect(fs.existsSync(emptyStrm)).toBe(false);
    expect(fs.existsSync(indexedStrm)).toBe(true);

    expect(pageErrors).toEqual([]);
  });
});
