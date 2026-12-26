import { describe, expect, it } from 'vitest';
import { installFetchRouter, makeConfig, makeTask, makeWorkflow } from '../test/fixtures';
import { fetchMock } from '../test/setup';
import { accountsApi } from './accounts';
import { authApi } from './auth';
import { drivesApi } from './drives';
import { fileManagerApi } from './filemanager';
import { integrationsApi } from './integrations';
import { logsApi } from './logs';
import { tasksApi } from './tasks';
import { workflowsApi } from './workflows';

describe('domain API modules', () => {
  it('accountsApi routes pool create/update, delete flags, and SA provision query params', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    await accountsApi.savePool({
      name: 'New Pool',
      account_ids: ['sa-1'],
      strategy: 'least_inflight',
      cooldown_base_secs: 60,
    });
    await accountsApi.savePool({
      id: 'pool-7',
      name: 'Existing Pool',
      account_ids: ['sa-1', 'sa-2'],
      strategy: 'round_robin',
      cooldown_base_secs: 30,
    });
    await accountsApi.deletePool('pool-7');
    await accountsApi.deletePool('pool-7', true);
    await accountsApi.listGcpProjects('acc-1');
    await accountsApi.listGcpProjects('acc-1', 'proj-42');
    await accountsApi.listOrgGroups('acc-1');
    await accountsApi.listFreeGroups();
    await accountsApi.listFreeGroups('acc-admin');
    await accountsApi.importRcloneConf('[gd]\ntype = drive');

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/pools',
      'PUT /api/pools/pool-7',
      'DELETE /api/pools/pool-7',
      'DELETE /api/pools/pool-7?delete_sa_members=true',
      'GET /api/sa-provision/gcp-projects?account_id=acc-1',
      'GET /api/sa-provision/gcp-projects?account_id=acc-1&project_id=proj-42',
      'GET /api/sa-provision/org-groups?account_id=acc-1',
      'GET /api/sa-provision/free-groups',
      'GET /api/sa-provision/free-groups?drive_admin_account_id=acc-admin',
      'POST /api/accounts/import-rclone',
    ]);
    expect(calls[9].body).toEqual({
      rclone_conf: '[gd]\ntype = drive',
      read_only_lock: true,
      auto_add_team_drives: true,
    });
  });

  it('accountsApi forwards AbortSignal for audit, pool test/probe, and SA drive checks', async () => {
    installFetchRouter({}, () => ({ ok: true }));
    const controller = new AbortController();

    await accountsApi.auditAccounts('pool-1', { signal: controller.signal });
    await accountsApi.testPoolAccounts('pool-1', { signal: controller.signal });
    await accountsApi.probePoolRoles('pool-1', 'drv-1', { signal: controller.signal });
    await accountsApi.checkSaProvisionDrives(
      { drive_admin_account_id: 'acc-1', drive_ids: ['drv-1'] },
      { signal: controller.signal }
    );

    expect(fetchMock).toHaveBeenCalledTimes(4);
    for (const [, init] of fetchMock.mock.calls) {
      expect((init as RequestInit | undefined)?.signal).toBe(controller.signal);
    }
  });

  it('accountsApi routes OAuth, service account import, CRUD, drive roles, cleanup, and health reset endpoints', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    await accountsApi.generateOAuthUrl({
      account_remark: 'Primary',
      client_id: 'cid',
      client_secret: 'csec',
      redirect_uri: 'http://localhost/cb',
      scope_mode: 'readonly',
    });
    await accountsApi.exchangeOAuthCode('auth-code', undefined, '  state-1  ');
    await accountsApi.exchangeOAuthCode('auth-code');
    await accountsApi.importServiceAccounts({
      sa_json_text: '{"client_email":"sa@test.iam.gserviceaccount.com"}',
      name_prefix: 'SA',
    });
    await accountsApi.listAccounts();
    await accountsApi.saveAccount({
      name: 'Acc 1',
      client_id: 'cid',
      client_secret: 'csec',
      refresh_token: 'rtok',
    });
    await accountsApi.deleteAccount('acc-1');
    await accountsApi.discoverDrives('acc-1');
    await accountsApi.updateAccountDriveRoles('acc-1', 'admin-1', ['drv-1'], 'reader');
    await accountsApi.cleanupInvalidAccounts({
      account_ids: ['acc-1'],
      mode: 'delete_accounts',
    });
    await accountsApi.resetAccountHealth('acc-1');

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/oauth/url',
      'POST /api/oauth/exchange',
      'POST /api/oauth/exchange',
      'POST /api/accounts/import-sa',
      'GET /api/accounts',
      'POST /api/accounts',
      'DELETE /api/accounts/acc-1',
      'POST /api/accounts/acc-1/discover-drives',
      'POST /api/accounts/acc-1/drive-roles',
      'POST /api/accounts/cleanup-invalid',
      'POST /api/accounts/acc-1/reset-health',
    ]);
    expect(calls[1].body).toEqual({ code_or_url: 'auth-code', state: 'state-1' });
    expect(calls[2].body).toEqual({ code_or_url: 'auth-code' });
    expect(calls[8].body).toEqual({
      admin_account_id: 'admin-1',
      drive_ids: ['drv-1'],
      role: 'reader',
    });
  });

  it('drivesApi builds pullTree calibration params, encodes browseTree parentId, and forces startDriveDedupe dry_run=false', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    await drivesApi.pullTree('drv-1');
    await drivesApi.pullTree('drv-1', true);
    await drivesApi.pullTree('drv-1', { recalibrate: true, continueCalibrate: true });
    await drivesApi.pullTree('drv-1', { continueCalibrate: true });
    await drivesApi.browseTree('drv-1', 'folder/with space&id');
    await drivesApi.runDriveIncremental('drv-1', true);
    await drivesApi.startDriveDedupe('drv-1', {
      dry_run: true,
      path_prefix: '/',
      merge_duplicate_dirs: true,
      dedupe_identical_files: true,
      size_mismatch_policy: 'keep_largest',
      clean_zero_byte_files: false,
      clean_empty_dirs: false,
    });
    await drivesApi.testSource({
      provider_type: 'open_list',
      provider_config_json: '{"host":"http://127.0.0.1:5244"}',
    });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/drives/drv-1/pull-tree',
      'POST /api/drives/drv-1/pull-tree?recalibrate=true',
      'POST /api/drives/drv-1/pull-tree?recalibrate=true',
      'POST /api/drives/drv-1/pull-tree?continue_calibrate=true',
      'GET /api/drives/drv-1/browse?parent_id=folder%2Fwith%20space%26id',
      'POST /api/drives/drv-1/incremental?dry_run=true',
      'POST /api/drives/drv-1/dedupe/start',
      'POST /api/drives/test-source',
    ]);
    expect(calls[6].body.dry_run).toBe(false);
    expect(calls[7].body.provider_type).toBe('open_list');
  });

  it('fileManagerApi builds query strings, raw URLs, and copy/move delete_source flags', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    expect(fileManagerApi.fmRawUrl({ medium: 'local', item_id: '/data/a b.srt' })).toBe(
      '/api/fm/raw?medium=local&item_id=%2Fdata%2Fa+b.srt'
    );
    expect(fileManagerApi.fmRawUrl({ medium: 'cloud', drive_id: 'drv-1', item_id: 'node-1' })).toBe(
      '/api/fm/raw?medium=cloud&item_id=node-1&drive_id=drv-1'
    );

    await fileManagerApi.fmDeleteRoot('root/with space');
    await fileManagerApi.fmList({
      medium: 'cloud',
      drive_id: 'drv-1',
      folder_id: 'fld-1',
      live: true,
    });
    await fileManagerApi.fmSearch({
      medium: 'local',
      root_path: '/data/strm',
      q: 'matrix',
      kind: 'video',
      limit: 25,
    });
    await fileManagerApi.fmPreview({ medium: 'local', item_id: '/data/test.nfo' });
    await fileManagerApi.fmCopy({
      src_medium: 'local',
      item_ids: ['a'],
      dst_medium: 'local',
      dst_path: '/dst',
    });
    await fileManagerApi.fmMove({
      src_medium: 'local',
      item_ids: ['a'],
      dst_medium: 'local',
      dst_path: '/dst',
    });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'DELETE /api/fm/roots/root%2Fwith%20space',
      'GET /api/fm/list?medium=cloud&drive_id=drv-1&folder_id=fld-1&live=true',
      'GET /api/fm/search?medium=local&q=matrix&root_path=%2Fdata%2Fstrm&kind=video&limit=25',
      'GET /api/fm/preview?medium=local&item_id=%2Fdata%2Ftest.nfo',
      'POST /api/fm/copy',
      'POST /api/fm/move',
    ]);
    expect(calls[4].body.delete_source).toBe(false);
    expect(calls[5].body.delete_source).toBe(true);
  });

  it('fileManagerApi builds fmDownloadUrl query strings and posts fmPrepareArchive payloads', async () => {
    const calls = installFetchRouter({}, () => ({
      token: 'tok-9',
      download_url: '/api/fm/download-archive/tok-9',
      filename: 'bundle.zip',
      format: 'zip_store',
      file_count: 2,
      total_bytes: 1024,
    }));

    expect(fileManagerApi.fmDownloadUrl({ medium: 'local', item_id: '/data/a b.mkv' })).toBe(
      '/api/fm/download?medium=local&item_id=%2Fdata%2Fa+b.mkv'
    );
    expect(
      fileManagerApi.fmDownloadUrl({ medium: 'gdrive', drive_id: 'drv-1', item_id: 'node-42' })
    ).toBe('/api/fm/download?medium=gdrive&item_id=node-42&drive_id=drv-1');

    const res = await fileManagerApi.fmPrepareArchive({
      medium: 'local',
      item_ids: ['f1', 'f2'],
      format: 'zip_store',
    });
    await fileManagerApi.fmPrepareArchive({
      medium: 'gdrive',
      drive_id: 'drv-1',
      item_ids: ['n1'],
      format: 'tar_gz',
      archive_name: 'custom-export',
    });

    expect(res.download_url).toBe('/api/fm/download-archive/tok-9');
    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/fm/download-archive/prepare',
      'POST /api/fm/download-archive/prepare',
    ]);
    expect(calls[0].body).toEqual({
      medium: 'local',
      item_ids: ['f1', 'f2'],
      format: 'zip_store',
    });
    expect(calls[1].body).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      item_ids: ['n1'],
      format: 'tar_gz',
      archive_name: 'custom-export',
    });
  });

  it('fileManagerApi forwards AbortSignal for fmBatchRenamePreview and fmLocalOrganize', async () => {
    installFetchRouter({}, () => []);

    const previewController = new AbortController();
    await fileManagerApi.fmBatchRenamePreview(
      {
        medium: 'local',
        drive_id: '',
        items: [{ id: 'f1', name: 'a.mkv', is_dir: false, parent_id: '/data' }],
        rule: { mode: 'episode' },
      },
      { signal: previewController.signal }
    );

    expect(fetchMock).toHaveBeenLastCalledWith(
      '/api/fm/batch-rename/preview',
      expect.objectContaining({
        method: 'POST',
        signal: previewController.signal,
      })
    );

    const organizeController = new AbortController();
    await fileManagerApi.fmLocalOrganize(
      {
        root_path: '/data/strm',
        dry_run: true,
        clean_empty_dirs: true,
        clean_orphan_metas: true,
        clean_zero_files: true,
      },
      { signal: organizeController.signal }
    );

    expect(fetchMock).toHaveBeenLastCalledWith(
      '/api/fm/local-organize',
      expect.objectContaining({
        method: 'POST',
        signal: organizeController.signal,
      })
    );
  });

  it('tasksApi, workflowsApi, integrationsApi, logsApi, and authApi send expected methods and default payloads', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    const task = makeTask({ id: 'task-1' });
    const wf = makeWorkflow({ id: 'wf-1' });
    const cfg = makeConfig();

    await tasksApi.runTask('task-1', 'full_tree');
    await tasksApi.updateTask('task-1', task);
    await tasksApi.approveBatch('batch-1');
    await tasksApi.rejectBatch('batch-1');
    await workflowsApi.runWorkflow('wf-1');
    await workflowsApi.rotateWorkflowToken('wf-1');
    await workflowsApi.updateWorkflow('wf-1', wf);
    await integrationsApi.testOutboundWebhook(
      {
        id: 'wh-1',
        name: 'Hook',
        enabled: true,
        url: 'https://hook.test',
        timeout_seconds: 10,
        secret: '',
        format: 'native_json',
        notify_unmatched: false,
        expand_folder_delete: false,
        headers: {},
        custom_body_template: '{}',
        path_mappings: [],
        regex_mappings: [],
      },
      '/Movies/Test.strm'
    );
    await logsApi.clearMemLogs();
    await logsApi.clearFileLogs();
    await authApi.saveConfig(cfg);
    await authApi.resumeJob('job-1');
    await authApi.cancelJob('job-1');

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'POST /api/tasks/task-1/run',
      'PUT /api/tasks/task-1',
      'POST /api/approvals/batch-1/approve',
      'DELETE /api/approvals/batch-1',
      'POST /api/workflows/wf-1/run',
      'POST /api/workflows/wf-1/rotate-token',
      'PUT /api/workflows/wf-1',
      'POST /api/test/outbound-webhook',
      'POST /api/logs/clear-mem',
      'POST /api/logs/clear-files',
      'PUT /api/config',
      'POST /api/jobs/job-1/resume',
      'POST /api/jobs/job-1/cancel',
    ]);

    expect(calls[0].body).toEqual({
      mode: 'full_tree',
      refresh_tree_first: false,
      dry_run: false,
      duplicate_policy: 'skip',
    });
    expect(calls[4].body).toEqual({
      entry_node_ids: [],
      payload: {},
      async: true,
    });
    expect(calls[7].body.action).toBe('create');
  });

  it('authApi.getDashboardMedia sanitizes limit to positive finite integers only', async () => {
    const calls = installFetchRouter({}, () => ({ ok: true }));

    await authApi.getDashboardMedia();
    await authApi.getDashboardMedia({ includeEmby: false, limit: 50 });
    await authApi.getDashboardMedia({ force: true, limit: 12.9 });
    await authApi.getDashboardMedia({ limit: 0 });
    await authApi.getDashboardMedia({ limit: -5 });
    await authApi.getDashboardMedia({ limit: 0.7 });
    await authApi.getDashboardMedia({ limit: Number.NaN });
    await authApi.getDashboardMedia({ limit: Number.POSITIVE_INFINITY });
    await authApi.getDashboardMedia({ limit: Number.NEGATIVE_INFINITY });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'GET /api/dashboard/media',
      'GET /api/dashboard/media?include_emby=false&limit=50',
      'GET /api/dashboard/media?force=true&limit=12',
      'GET /api/dashboard/media',
      'GET /api/dashboard/media',
      'GET /api/dashboard/media',
      'GET /api/dashboard/media',
      'GET /api/dashboard/media',
      'GET /api/dashboard/media',
    ]);
  });
});
