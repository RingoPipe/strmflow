import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DrivesPanel } from './DrivesPanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { registerJobPollTrigger, setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import type { AccountDriveRole, AccountPool, GoogleAccount } from '../types/accounts';
import type { ActiveJob } from '../types/common';
import type {
  CloudNode,
  DriveDedupeReport,
  DriveDuplicatesSummary,
  DriveRecord,
} from '../types/drives';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeDrive,
  makePool,
} from '../test/fixtures';

function makeDuplicateSummary(
  overrides: Partial<DriveDuplicatesSummary> = {}
): DriveDuplicatesSummary {
  return {
    groups: [
      {
        drive_id: 'drv-1',
        parent_id: 'root',
        parent_path: '/Media Team Drive',
        name: 'Movies',
        is_dir: true,
        count: 2,
        node_ids: ['dir-1', 'dir-2'],
        conflict_kind: 'dir_duplicate',
        nodes: [
          {
            id: 'dir-1',
            size: 0,
            md5_checksum: '',
            modified_time: 1700000000,
            mime_type: 'application/vnd.google-apps.folder',
            child_count: 10,
          },
          {
            id: 'dir-2',
            size: 0,
            md5_checksum: '',
            modified_time: 1700000100,
            mime_type: 'application/vnd.google-apps.folder',
            child_count: 2,
          },
        ],
      },
      {
        drive_id: 'drv-1',
        parent_id: 'dir-1',
        parent_path: '/Media Team Drive/Movies',
        name: 'Interstellar.mkv',
        is_dir: false,
        count: 2,
        node_ids: ['f-1', 'f-2'],
        conflict_kind: 'file_size_mismatch',
        nodes: [
          {
            id: 'f-1',
            size: 1024 * 1024 * 800,
            md5_checksum: 'aaa',
            modified_time: 1700000200,
            mime_type: 'video/x-matroska',
            child_count: 0,
          },
          {
            id: 'f-2',
            size: 1024 * 1024 * 400,
            md5_checksum: 'bbb',
            modified_time: 1700000100,
            mime_type: 'video/x-matroska',
            child_count: 0,
          },
        ],
      },
    ],
    total_duplicate_groups: 2,
    duplicate_dir_groups: 1,
    duplicate_file_identical_groups: 0,
    duplicate_file_mismatch_groups: 1,
    duplicate_file_zero_groups: 0,
    standalone_zero_byte_files: 3,
    empty_dirs: 4,
    account_read_only: false,
    ...overrides,
  };
}

function makeDedupeReport(overrides: Partial<DriveDedupeReport> = {}): DriveDedupeReport {
  return {
    drive_id: 'drv-1',
    drive_name: 'Media Team Drive',
    dry_run: true,
    duration_ms: 120,
    dirs_merged: 1,
    children_moved: 2,
    duplicate_dirs_trashed: 1,
    identical_files_trashed: 0,
    mismatch_files_trashed: 1,
    mismatch_files_renamed: 0,
    mismatch_groups_skipped: 0,
    zero_byte_files_trashed: 3,
    empty_dirs_trashed: 4,
    remaining_duplicate_groups: 0,
    actions: [],
    errors: [],
    ...overrides,
  };
}

function makeCloudNode(overrides: Partial<CloudNode> = {}): CloudNode {
  return {
    id: 'node-1',
    drive_id: 'drv-1',
    parent_id: 'drv-1',
    name: 'Anime',
    mime_type: 'application/vnd.google-apps.folder',
    is_dir: true,
    size: 0,
    md5_checksum: '',
    modified_time: 1700000000,
    ...overrides,
  };
}

interface RenderPanelOptions extends Partial<Parameters<typeof DrivesPanel>[0]> {
  drives?: DriveRecord[];
  accounts?: GoogleAccount[];
  pools?: AccountPool[];
  accountDriveRoles?: AccountDriveRole[];
  onTriggerJobPoll?: ReturnType<typeof vi.fn>;
}

function renderPanel(props: RenderPanelOptions = {}) {
  const onTriggerJobPoll = props.onTriggerJobPoll ?? vi.fn();
  const onCreateTaskFromFolders = props.onCreateTaskFromFolders ?? vi.fn();

  setAppDomainsStateForTest({
    drives: props.drives ?? [makeDrive()],
    accounts: props.accounts ?? [makeAccount()],
    pools: props.pools ?? [],
    accountDriveRoles: props.accountDriveRoles ?? [],
  });
  registerJobPollTrigger(onTriggerJobPoll);

  const view = render(
    <ConfirmProvider>
      <DrivesPanel
        activeJobs={props.activeJobs ?? []}
        jobsFetchedAt={props.jobsFetchedAt ?? Date.now()}
        presetDupDriveId={props.presetDupDriveId}
        onClearPresetDupDriveId={props.onClearPresetDupDriveId}
        onCreateTaskFromFolders={onCreateTaskFromFolders}
      />
    </ConfirmProvider>
  );

  return { ...view, onTriggerJobPoll, onCreateTaskFromFolders };
}

describe('DrivesPanel', () => {
  it('renders empty state when no drives exist and supports adding and importing drives', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/drives': () => [],
      'GET /api/accounts': () => [],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/drives': (req) => ({ ...makeDrive(), ...req.body }),
      'POST /api/drives/import-bench-db': () => ({ drives_imported: 2, nodes_imported: 1500 }),
    });

    renderPanel({
      drives: [],
      accounts: [makeAccount({ id: 'acc-1', name: 'Primary OAuth' })],
    });

    expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();

    // Open Add Drive modal and submit
    await user.click(screen.getByRole('button', { name: /添加网盘/ }));
    const addDialog = await screen.findByRole('dialog', { name: '手动添加网盘' });
    await user.type(within(addDialog).getByRole('textbox', { name: /Drive ID/ }), '0ABcDefGhIjK');
    await user.type(within(addDialog).getByRole('textbox', { name: /显示名称/ }), '4K Library');
    await user.type(within(addDialog).getByRole('textbox', { name: '备注' }), 'Main team drive');
    await user.click(within(addDialog).getByRole('button', { name: '确定' }));

    await waitFor(() => {
      const addCall = calls.find((c) => c.method === 'POST' && c.url === '/api/drives');
      expect(addCall).toBeDefined();
      expect(addCall?.body).toMatchObject({
        account_id: 'acc-1',
        drive_id: '0ABcDefGhIjK',
        drive_name: '4K Library',
        remark: 'Main team drive',
        is_team_drive: true,
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已添加网盘' })
    );
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/drives')).toBe(true);
    });

    // Open Import Snapshot modal and submit
    await user.click(screen.getByRole('button', { name: /导入快照/ }));
    const importDialog = await screen.findByRole('dialog', { name: '导入外部 SQLite 目录树快照' });
    await user.type(within(importDialog).getByLabelText(/SQLite 路径/), '/data/bench.db');
    await user.click(within(importDialog).getByRole('button', { name: '开始导入' }));

    await waitFor(() => {
      const importCall = calls.find(
        (c) => c.method === 'POST' && c.url === '/api/drives/import-bench-db'
      );
      expect(importCall).toBeDefined();
      expect(importCall?.body).toEqual({ sqlite_path: '/data/bench.db', account_id: 'acc-1' });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '导入 2 个盘，1500 节点' })
    );
  });

  it('edits a drive, runs incremental/pull-tree/watch actions, and guards destructive drive deletion', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({
      drive_id: 'drv-1',
      drive_name: 'Media Team Drive',
      remark: 'Original note',
      watch_channel_id: '',
    });

    const calls = installFetchRouter({
      'GET /api/drives': () => [drive],
      'GET /api/accounts': () => [],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'PUT /api/drives/drv-1': (req) => ({
        drive: { ...drive, ...req.body },
        notice: null,
      }),
      'POST /api/drives/drv-1/incremental': () => [{ task_id: 'task-1' }],
      'POST /api/drives/drv-1/pull-tree': () => ({ started: true, message: '目录树拉取已启动' }),
      'POST /api/drives/drv-1/watch': () => ({ ...drive, watch_channel_id: 'ch-1' }),
      'DELETE /api/drives/drv-1': () => ({ ok: true }),
    });

    renderPanel({
      drives: [drive],
      pools: [makePool({ id: 'pool-1', name: 'SA Pool 1' })],
    });

    expect(screen.getByText('Media Team Drive')).toBeInTheDocument();
    expect(screen.getByText('共享盘')).toBeInTheDocument();

    // Edit drive modal
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '编辑网盘' }));
    const editDialog = await screen.findByRole('dialog', { name: '编辑网盘 - Media Team Drive' });
    const nameInput = within(editDialog).getByRole('textbox', { name: /网盘名称/ });
    await user.clear(nameInput);
    await user.type(nameInput, 'Renamed Drive');
    // Rename warning appears when drive_name changes
    expect(within(editDialog).getByText(/即将更改网盘根节点名/)).toBeInTheDocument();
    await user.click(within(editDialog).getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      const putCall = calls.find((c) => c.method === 'PUT' && c.url === '/api/drives/drv-1');
      expect(putCall).toBeDefined();
      expect(putCall?.body.drive_name).toBe('Renamed Drive');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已保存网盘配置' })
    );

    // Incremental sync
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '增量同步' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '增量完成，触发 1 个任务' })
      );
    });
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/tasks')).toBe(true);
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/approvals')).toBe(true);
    });

    // Register Push watch
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '注册 Push 监听' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已注册 Push' })
      );
    });

    // Destructive delete: cancel first -> no DELETE call
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除网盘' }));
    expect(await screen.findByText('确认移除网盘「Media Team Drive」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(calls.some((c) => c.method === 'DELETE')).toBe(false);

    // Destructive delete: confirm -> calls DELETE /api/drives/drv-1
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除网盘' }));
    await user.click(await screen.findByRole('button', { name: '确认移除' }));
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'DELETE' && c.url === '/api/drives/drv-1')).toBe(true);
    });
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/accounts')).toBe(true);
    });

    // Full tree pull with confirmation sets pending busy state and disables remove item
    await user.click(screen.getByRole('button', { name: '全量' }));
    expect(await screen.findByText('全量拉取目录树')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认拉取' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'info', text: '目录树拉取已启动' })
      );
    });
    await user.click(screen.getByRole('button', { name: '更多网盘操作：Media Team Drive' }));
    expect(await screen.findByRole('menuitem', { name: '移除网盘' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
  });

  it('renders active job progress controls and invokes pause/cancel job endpoints', async () => {
    const user = userEvent.setup();
    const activeJob: ActiveJob = {
      id: 'job-99',
      kind: 'tree_pull',
      target_id: 'drv-1',
      target_name: 'Media Team Drive',
      action_label: '全量拉取目录树',
      phase: '拉取目录节点中',
      processed: 50,
      total: 100,
      started_at: '2026-01-01T00:00:00Z',
      elapsed_seconds: 12,
      state: 'running',
      can_pause: true,
      can_cancel: true,
    };

    const calls = installFetchRouter({
      'POST /api/jobs/job-99/pause': () => ({ ok: true }),
      'POST /api/jobs/job-99/cancel': () => ({ ok: true }),
    });

    const { onTriggerJobPoll } = renderPanel({
      drives: [makeDrive()],
      activeJobs: [activeJob],
    });

    // Pause button in row / banner
    const pauseButtons = screen.getAllByRole('button', { name: /暂停/ });
    await user.click(pauseButtons[0]);
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/jobs/job-99/pause')).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已暂停「Media Team Drive」' })
    );
    expect(onTriggerJobPoll).toHaveBeenCalled();

    // Cancel requires confirmation dialog
    const stopButtons = screen.getAllByRole('button', { name: /停止/ });
    await user.click(stopButtons[0]);
    expect(await screen.findByText('停止网盘任务')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认停止' }));
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/jobs/job-99/cancel')).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '正在安全停止「Media Team Drive」...' })
    );
  });

  it('browses drive tree, selects folders via accessible checkboxes, and creates a task from selection', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/drives/drv-1/browse': (req) => {
        if (req.url.includes('parent_id=folder-anime')) {
          return {
            parent_id: 'folder-anime',
            current_path: '/Anime',
            items: [
              makeCloudNode({
                id: 'file-ep1',
                parent_id: 'folder-anime',
                name: 'Episode01.mkv',
                is_dir: false,
                size: 1024 * 1024 * 50,
              }),
            ],
          };
        }
        return {
          parent_id: '',
          current_path: '/',
          items: [
            makeCloudNode({ id: 'folder-anime', name: 'Anime', is_dir: true }),
            makeCloudNode({ id: 'folder-movies', name: 'Movies', is_dir: true }),
          ],
        };
      },
    });

    const { onCreateTaskFromFolders } = renderPanel();

    const tablist = screen.getByRole('tablist');
    expect(tablist).toBeInTheDocument();

    // Switch to tree tab via tab click
    await user.click(screen.getByRole('tab', { name: /目录树浏览与选目录/ }));
    expect(await screen.findByRole('button', { name: 'Anime' })).toBeInTheDocument();

    // Batch create button is disabled until a folder is checked
    const batchBtn = screen.getByRole('button', { name: /以勾选的 0 个文件夹新建任务/ });
    expect(batchBtn).toBeDisabled();

    // Check Anime folder using accessible checkbox label
    await user.click(screen.getByRole('checkbox', { name: '选择文件夹 Anime' }));
    const enabledBatchBtn = screen.getByRole('button', { name: /以勾选的 1 个文件夹新建任务/ });
    expect(enabledBatchBtn).toBeEnabled();
    await user.click(enabledBatchBtn);

    expect(onCreateTaskFromFolders).toHaveBeenCalledWith('drv-1', [
      {
        cloud_path: '/Anime',
        cloud_folder_id: 'folder-anime',
        strm_sub_dir: 'Anime',
        local_mount_path: '',
      },
    ]);

    // Drill into Anime subfolder
    await user.click(screen.getByRole('button', { name: 'Anime' }));
    expect(await screen.findByText('Episode01.mkv')).toBeInTheDocument();
  });

  it('loads duplicates, filters duplicate groups, and runs dry-run + confirmed dedupe flow', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/drives/drv-1/duplicates': () => makeDuplicateSummary(),
      'POST /api/drives/drv-1/dedupe': () => makeDedupeReport(),
      'POST /api/drives/drv-1/dedupe/start': () => ({
        started: true,
        message: '后台整合任务已启动',
      }),
    });

    const { onTriggerJobPoll } = renderPanel();

    await user.click(screen.getByRole('tab', { name: /重名检测与整合/ }));

    // Both duplicate items appear initially
    expect(await screen.findByText('Movies')).toBeInTheDocument();
    expect(screen.getByText('Interstellar.mkv')).toBeInTheDocument();

    // Click summary card to filter to dir_duplicate only
    await user.click(screen.getByRole('button', { name: /同名目录（优先合并）/ }));
    expect(screen.getByText('Movies')).toBeInTheDocument();
    expect(screen.queryByText('Interstellar.mkv')).not.toBeInTheDocument();

    // Open Dedupe modal
    await user.click(screen.getByRole('button', { name: /一键整合（合并与去重）/ }));
    const dedupeDialog = await screen.findByRole('dialog', {
      name: /一键整合（合并同名目录 \/ 去重 \/ 清理空项）/,
    });

    // Execute button is disabled before dry-run preview
    const execBtn = within(dedupeDialog).getByRole('button', { name: /确认执行整合/ });
    expect(execBtn).toBeDisabled();

    // Run dry-run preview
    await user.click(within(dedupeDialog).getByRole('button', { name: /生成预览 \(Dry-Run\)/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'info', text: '预览完成，预计剩余重名组：0' })
      );
    });
    expect(execBtn).toBeEnabled();

    // Trigger live execution -> confirm dialog -> calls /dedupe/start
    await user.click(execBtn);
    expect(await screen.findByText('执行云端整合')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '开始整合' }));

    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/drives/drv-1/dedupe/start')).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '后台整合任务已启动' })
    );
    expect(onTriggerJobPoll).toHaveBeenCalled();
  });

  it('surfaces error feedback when duplicates API fails', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/drives/drv-1/duplicates': () => jsonResponse({ error: '扫描失败' }, 500),
    });

    renderPanel();
    await user.click(screen.getByRole('tab', { name: /重名检测与整合/ }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '扫描失败' })
      );
    });
  });

  it('resets AddDriveModal and ImportBenchDbModal fields on reopen after discard or submit', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/drives': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/drives': (req) => ({ ...makeDrive(), ...req.body }),
      'POST /api/drives/import-bench-db': () => ({ drives_imported: 1, nodes_imported: 10 }),
    });

    const accounts = [
      makeAccount({ id: 'acc-1', name: 'Primary OAuth' }),
      makeAccount({ id: 'acc-2', name: 'Secondary OAuth' }),
    ];

    renderPanel({ drives: [], accounts });

    await user.click(screen.getByRole('button', { name: /添加网盘/ }));
    const addDialog1 = await screen.findByRole('dialog', { name: '手动添加网盘' });
    await user.selectOptions(
      within(addDialog1).getByRole('combobox', { name: /授权账号/ }),
      'acc-2'
    );
    await user.type(within(addDialog1).getByRole('textbox', { name: /Drive ID/ }), '0ADiscardMe');
    await user.type(within(addDialog1).getByRole('textbox', { name: /显示名称/ }), 'Temporary');
    await user.click(within(addDialog1).getByRole('button', { name: '取消' }));
    await user.click(await screen.findByRole('button', { name: '放弃修改' }));
    expect(screen.queryByRole('dialog', { name: '手动添加网盘' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /添加网盘/ }));
    const addDialog2 = await screen.findByRole('dialog', { name: '手动添加网盘' });
    expect(within(addDialog2).getByRole('combobox', { name: /授权账号/ })).toHaveValue('acc-1');
    expect(within(addDialog2).getByRole('textbox', { name: /Drive ID/ })).toHaveValue('');
    expect(within(addDialog2).getByRole('textbox', { name: /显示名称/ })).toHaveValue('');

    await user.type(within(addDialog2).getByRole('textbox', { name: /Drive ID/ }), '0ASavedDrive');
    await user.type(within(addDialog2).getByRole('textbox', { name: /显示名称/ }), 'Saved');
    await user.click(within(addDialog2).getByRole('button', { name: '确定' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '手动添加网盘' })).not.toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /添加网盘/ }));
    const addDialog3 = await screen.findByRole('dialog', { name: '手动添加网盘' });
    expect(within(addDialog3).getByRole('textbox', { name: /Drive ID/ })).toHaveValue('');
    expect(within(addDialog3).getByRole('textbox', { name: /显示名称/ })).toHaveValue('');
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: /导入快照/ }));
    const importDialog1 = await screen.findByRole('dialog', { name: '导入外部 SQLite 目录树快照' });
    await user.type(within(importDialog1).getByLabelText(/SQLite 路径/), '/tmp/old.db');
    await user.selectOptions(within(importDialog1).getByLabelText(/绑定账号/), 'acc-2');
    await user.keyboard('{Escape}');
    await user.click(await screen.findByRole('button', { name: '放弃修改' }));
    expect(
      screen.queryByRole('dialog', { name: '导入外部 SQLite 目录树快照' })
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /导入快照/ }));
    const importDialog2 = await screen.findByRole('dialog', { name: '导入外部 SQLite 目录树快照' });
    expect(within(importDialog2).getByLabelText(/SQLite 路径/)).toHaveValue('');
    expect(within(importDialog2).getByLabelText(/绑定账号/)).toHaveValue('acc-1');
  });

  it('falls back to activeJobsStore when props are omitted and handles empty-drive tab switches and presetDupDriveId', async () => {
    const user = userEvent.setup();
    const onClearPresetDupDriveId = vi.fn();
    const calls = installFetchRouter({
      'GET /api/drives/drv-preset/duplicates': () => makeDuplicateSummary(),
    });

    setAppDomainsStateForTest({
      drives: [],
      accounts: [makeAccount()],
      pools: [],
      accountDriveRoles: [],
    });

    const { rerender } = render(
      <ConfirmProvider>
        <DrivesPanel onCreateTaskFromFolders={vi.fn()} />
      </ConfirmProvider>
    );

    // Switching to tree and duplicates with 0 drives should not trigger API calls
    await user.click(screen.getByRole('tab', { name: /目录树浏览与选目录/ }));
    expect(await screen.findByText('网盘目录树')).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: /重名检测与整合/ }));
    expect(await screen.findByText('同目录重名项')).toBeInTheDocument();
    expect(calls).toHaveLength(0);

    // Passing presetDupDriveId loads duplicates and clears the preset
    rerender(
      <ConfirmProvider>
        <DrivesPanel
          presetDupDriveId="drv-preset"
          onClearPresetDupDriveId={onClearPresetDupDriveId}
          onCreateTaskFromFolders={vi.fn()}
        />
      </ConfirmProvider>
    );

    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'GET' && c.url === '/api/drives/drv-preset/duplicates')
      ).toBe(true);
    });
    expect(onClearPresetDupDriveId).toHaveBeenCalledTimes(1);
  });

  it('preserves currently selected drive when switching tabs back to duplicates', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/drives/drv-1/duplicates': () => makeDuplicateSummary(),
      'GET /api/drives/drv-2/duplicates': () =>
        makeDuplicateSummary({ total_duplicate_groups: 1, duplicate_dir_groups: 5 }),
    });

    renderPanel({
      drives: [
        makeDrive({ drive_id: 'drv-1', drive_name: 'Drive One' }),
        makeDrive({ drive_id: 'drv-2', drive_name: 'Drive Two' }),
      ],
    });

    await user.click(screen.getByRole('tab', { name: /重名检测与整合/ }));
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/drives/drv-1/duplicates')).toBe(true);
    });

    const driveSelect = await screen.findByRole('combobox', { name: '选择重名检测网盘' });
    await user.selectOptions(driveSelect, 'drv-2');
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/drives/drv-2/duplicates')).toBe(true);
      expect(screen.getByRole('option', { name: '仅看同名目录 (5)' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /重新扫描/ })).toBeEnabled();
      expect(screen.getByRole('button', { name: /重新扫描/ })).not.toHaveAttribute('aria-busy');
    });
    const drv1CallsBeforeSwitch = calls.filter(
      (c) => c.url === '/api/drives/drv-1/duplicates'
    ).length;

    // Switching back to list and then duplicates should keep drv-2 selected without reloading drv-1
    await user.click(screen.getByRole('tab', { name: /网盘列表/ }));
    await user.click(screen.getByRole('tab', { name: /重名检测与整合/ }));
    expect(await screen.findByRole('combobox', { name: '选择重名检测网盘' })).toHaveValue('drv-2');
    expect(calls.filter((c) => c.url === '/api/drives/drv-1/duplicates')).toHaveLength(
      drv1CallsBeforeSwitch
    );
  });
});
