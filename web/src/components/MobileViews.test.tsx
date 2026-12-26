import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { authApi } from '../api/auth';
import {
  installFetchRouter,
  makeAccount,
  makeConfig,
  makeDrive,
  makeFmEntry,
  makeMedium,
  makeOverview,
  makePool,
  makeTask,
} from '../test/fixtures';
import type { ActiveJob } from '../types/common';
import { AccountPoolTab } from './AccountPoolTab';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { DrivesListTable } from './drives/list/DrivesListTable';
import { EmbyServersTable } from './emby-plugin/EmbyServersTable';
import { FilePaneProvider } from './file-manager/context/FilePaneProvider';
import { FilePaneMobileRow } from './file-manager/FilePaneRow';
import { FilePaneTable } from './file-manager/FilePaneTable';
import type { FilePaneController } from './file-manager/hooks/useFilePaneState';
import { ExecutionBatchesTab } from './logs-center/ExecutionBatchesTab';
import { OutboundWebhooksTab } from './notify-pipelines/OutboundWebhooksTab';
import { AccountMobileCard } from './oauth-studio/AccountTableRow';
import { AlistTargetsTab } from './storage/AlistTargetsTab';
import { MountChecksTab } from './storage/MountChecksTab';
import { RcloneTargetsTab } from './storage/RcloneTargetsTab';
import { TasksListProvider } from './tasks/list/TasksListProvider';
import { TasksListTable } from './tasks/TasksListTable';
import { registerJobPollTrigger } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';

describe('Mobile responsive card views', () => {
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('767px'),
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }));
  });

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
  });

  it('renders mobile cards and triggers actions for accounts, drives, and tasks', () => {
    const onToggleSa = vi.fn();
    const onResetHealth = vi.fn().mockResolvedValue(undefined);
    const onEditAcc = vi.fn();
    const onEditDrive = vi.fn();
    const onRunTask = vi.fn();
    const account = makeAccount({ id: 'sa-1', name: 'SA Worker', auth_type: 'service_account' });
    const drive = makeDrive({ remark: '主库' });
    const task = makeTask();

    render(
      <ConfirmProvider>
        <AccountMobileCard
          account={account}
          health={{
            account_id: account.id,
            status: 'cooling',
            inflight: 0,
            total_requests: 5,
            total_errors: 1,
            avg_latency_ms: 80,
            consecutive_failures: 1,
            cooldown_remaining_secs: 30,
            dead_reason: null,
            denied_drives: [],
          }}
          saChecked={false}
          isScanning={false}
          onToggleSa={onToggleSa}
          onResetHealth={onResetHealth}
          onScanDrives={vi.fn().mockResolvedValue(undefined)}
          onRemovePersonalDrive={vi.fn().mockResolvedValue(undefined)}
          onAddPersonalDrive={vi.fn().mockResolvedValue(undefined)}
          onEdit={onEditAcc}
          onDirectCleanup={vi.fn()}
          onDelete={vi.fn().mockResolvedValue(undefined)}
        />
        <DrivesListTable
          drives={[drive]}
          accounts={[account]}
          pools={[]}
          driveJobById={new Map()}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          actions={{
            onBrowse: vi.fn(),
            onFullTreePull: vi.fn().mockResolvedValue(undefined),
            onIncrementalSync: vi.fn().mockResolvedValue(undefined),
            onToggleWatch: vi.fn().mockResolvedValue(undefined),
            onLoadDuplicates: vi.fn(),
            onEditDrive,
            onDeleteDrive: vi.fn().mockResolvedValue(undefined),
            onControlJob: vi.fn().mockResolvedValue(undefined),
          }}
        />
        <TasksListProvider
          value={{
            tasks: [task],
            filtered: [task],
            drives: [drive],
            pools: [],
            accounts: [account],
            activeJobs: [],
            kw: '',
            statusFilter: 'all',
            driveFilter: '',
            runningTaskId: '',
            runningLabel: '',
            syncingAll: false,
            onKwChange: vi.fn(),
            onStatusFilterChange: vi.fn(),
            onDriveFilterChange: vi.fn(),
            onCreateNew: vi.fn(),
            onEditTask: vi.fn(),
            onCloneTask: vi.fn(),
            onRunTask,
          }}
        >
          <TasksListTable />
        </TasksListProvider>
      </ConfirmProvider>
    );

    fireEvent.click(screen.getByLabelText('选择 Service Account SA Worker'));
    expect(onToggleSa).toHaveBeenCalledWith('sa-1', true);

    fireEvent.click(screen.getByLabelText('重置冷却/异常状态'));
    expect(onResetHealth).toHaveBeenCalledWith(account);

    fireEvent.click(screen.getByRole('button', { name: '编辑 SA Worker' }));
    expect(onEditAcc).toHaveBeenCalledWith(account);

    fireEvent.click(screen.getByText('备注：主库'));
    expect(onEditDrive).toHaveBeenCalledWith(drive);

    fireEvent.click(screen.getByRole('button', { name: '树同步' }));
    expect(onRunTask).toHaveBeenCalledWith(task, 'full_tree', false);
  });

  it('renders mobile cards and triggers actions for batches, storage, emby, webhooks, and files', () => {
    const onSelectDetail = vi.fn();
    const onOpenEntry = vi.fn();
    const onRowSelect = vi.fn();
    const onOpenMenu = vi.fn();
    const onRcToggle = vi.fn().mockResolvedValue(undefined);
    const onRcTest = vi.fn().mockResolvedValue(undefined);
    const onRcEdit = vi.fn();
    const onRcDelete = vi.fn().mockResolvedValue(undefined);
    const onAlToggle = vi.fn().mockResolvedValue(undefined);
    const onAlTest = vi.fn().mockResolvedValue(undefined);
    const onAlEdit = vi.fn();
    const onAlDelete = vi.fn().mockResolvedValue(undefined);
    const onMcToggle = vi.fn().mockResolvedValue(undefined);
    const onMcTest = vi.fn().mockResolvedValue(undefined);
    const onMcEdit = vi.fn();
    const onMcDelete = vi.fn().mockResolvedValue(undefined);
    const onEmToggle = vi.fn().mockResolvedValue(undefined);
    const onEmTest = vi.fn().mockResolvedValue(undefined);
    const onEmEdit = vi.fn();
    const onEmDelete = vi.fn().mockResolvedValue(undefined);
    const onWhToggle = vi.fn().mockResolvedValue(undefined);
    const onWhEdit = vi.fn();
    const onWhDelete = vi.fn().mockResolvedValue(undefined);
    const entry = makeFmEntry({ is_dir: true, name: 'Season 1', media_kind: 'folder' });

    render(
      <>
        <ExecutionBatchesTab
          panelId="p-batch"
          labelledBy="t-batch"
          historyCount={1}
          filteredHistory={[
            [
              '2026-01-01T00:00:00Z',
              {
                task_id: 'task-1',
                task_name: 'Movies Sync',
                mode: 'full_tree',
                dry_run: false,
                duration_ms: 1000,
                strm_created: 3,
                strm_updated: 1,
                strm_deleted: 1,
                folders_fast_deleted: 0,
                meta_downloaded: 0,
                meta_uploaded: 0,
                meta_deleted_or_gc: 0,
                duplicate_siblings_spared: 0,
                wash_upgrades_refreshed: 0,
                circuit_breaker_triggered: false,
                pending_approval_id: '',
                errors: [],
                sample_actions: ['+ /Movies/A.strm'],
              },
            ],
          ]}
          taskNames={['Movies Sync']}
          taskFilter="ALL"
          modeFilter="ALL"
          onlyEffective={false}
          onTaskFilterChange={vi.fn()}
          onModeFilterChange={vi.fn()}
          onOnlyEffectiveChange={vi.fn()}
          onSelectDetail={onSelectDetail}
        />
        <RcloneTargetsTab
          targets={[
            {
              id: 'rc-1',
              name: 'RC Main',
              enabled: true,
              host: 'http://127.0.0.1:5572',
              endpoint: '/vfs/refresh',
              username: '',
              password: '',
              timeout_seconds: 10,
              wait_sync: true,
              mappings: [],
              regex_mappings: [],
            },
          ]}
          onToggle={onRcToggle}
          onTest={onRcTest}
          onEdit={onRcEdit}
          onDelete={onRcDelete}
        />
        <AlistTargetsTab
          targets={[
            {
              id: 'al-1',
              name: 'Alist Main',
              enabled: true,
              host: 'http://127.0.0.1:5244',
              token: '',
              timeout_seconds: 10,
              mappings: [],
              regex_mappings: [],
            },
          ]}
          onToggle={onAlToggle}
          onTest={onAlTest}
          onEdit={onAlEdit}
          onDelete={onAlDelete}
        />
        <MountChecksTab
          checks={[
            {
              id: 'mc-1',
              name: 'Mount Guard',
              enabled: true,
              sign_file: '/mnt/gd/.ok',
              sign_file_url: 'https://example.com/.ok',
            },
          ]}
          onToggle={onMcToggle}
          onTest={onMcTest}
          onEdit={onMcEdit}
          onDelete={onMcDelete}
        />
        <EmbyServersTable
          servers={[
            {
              id: 'em-1',
              name: 'Main Emby',
              enabled: true,
              host: 'http://127.0.0.1:8096',
              public_host: 'https://emby.example.com',
              api_key: 'key',
              time_delay: 5,
              refresh_on_strm: true,
              refresh_on_metadata: true,
              refresh_on_wash: true,
              path_mappings: [],
            },
          ]}
          onToggleEnabled={onEmToggle}
          onTestServer={onEmTest}
          onEditServer={onEmEdit}
          onDeleteServer={onEmDelete}
        />
        <OutboundWebhooksTab
          webhooks={[
            {
              id: 'wh-1',
              name: 'Discord Hook',
              enabled: true,
              url: 'https://discord.example.com/hook',
              timeout_seconds: 10,
              secret: '',
              format: 'native_json',
              notify_unmatched: false,
              expand_folder_delete: false,
              headers: {},
              custom_body_template: '',
              path_mappings: [],
              regex_mappings: [],
            },
          ]}
          onToggleEnabled={onWhToggle}
          onEdit={onWhEdit}
          onDelete={onWhDelete}
        />
        <FilePaneMobileRow
          idx={0}
          entry={entry}
          checked={false}
          isMenuOpen={false}
          viewFlags={{
            compact: false,
            readOnly: false,
            isGdrive: false,
            busyAction: false,
            showGlobalPath: false,
          }}
          handlers={{
            measureElement: vi.fn(),
            onRowSelect,
            onOpenEntry,
            onStartRename: vi.fn(),
            onDeleteEntry: vi.fn().mockResolvedValue(undefined),
            onOpenRowContextMenu: vi.fn(),
            onOpenRowContextMenuFromElement: onOpenMenu,
            onCloseContextMenu: vi.fn(),
            onRowDragStart: vi.fn(),
            onRowDragEnd: vi.fn(),
            onDragOverTarget: vi.fn(),
            onClearDropHighlight: vi.fn(),
            onDropOnTarget: vi.fn(),
          }}
        />
      </>
    );

    fireEvent.click(screen.getByRole('button', { name: /执行明细/ }));
    expect(onSelectDetail).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText('选择 Season 1'));
    expect(onRowSelect).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByText('Season 1'));
    expect(onOpenEntry).toHaveBeenCalledWith(entry);
    fireEvent.click(screen.getByRole('button', { name: '更多操作 Season 1' }));
    expect(onOpenMenu).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('switch', { name: '启用 Rclone RC Main' }));
    fireEvent.click(screen.getByRole('button', { name: '删除 Rclone RC Main' }));
    fireEvent.click(screen.getByRole('switch', { name: '启用 Alist Alist Main' }));
    fireEvent.click(screen.getByRole('button', { name: '删除 Alist Alist Main' }));
    fireEvent.click(screen.getByRole('switch', { name: '启用掉盘检测 Mount Guard' }));
    fireEvent.click(screen.getByRole('button', { name: '探活测试' }));
    fireEvent.click(screen.getByRole('button', { name: '删除掉盘检测 Mount Guard' }));
    fireEvent.click(screen.getByRole('switch', { name: '启用服务器 Main Emby' }));
    fireEvent.click(screen.getByRole('button', { name: '测试连接' }));
    fireEvent.click(screen.getByRole('button', { name: '删除服务器 Main Emby' }));
    fireEvent.click(screen.getByRole('switch', { name: '启用 Webhook Discord Hook' }));
    fireEvent.click(screen.getByRole('button', { name: '编辑 / 测试' }));
    fireEvent.click(screen.getByRole('button', { name: '删除 Webhook Discord Hook' }));

    for (const btn of screen.getAllByRole('button', { name: '测试' })) {
      fireEvent.click(btn);
    }
    for (const btn of screen.getAllByRole('button', { name: '编辑' })) {
      fireEvent.click(btn);
    }

    expect(onRcToggle).toHaveBeenCalledTimes(1);
    expect(onRcTest).toHaveBeenCalledTimes(1);
    expect(onRcEdit).toHaveBeenCalledTimes(1);
    expect(onRcDelete).toHaveBeenCalledTimes(1);
    expect(onAlToggle).toHaveBeenCalledTimes(1);
    expect(onAlTest).toHaveBeenCalledTimes(1);
    expect(onAlEdit).toHaveBeenCalledTimes(1);
    expect(onAlDelete).toHaveBeenCalledTimes(1);
    expect(onMcToggle).toHaveBeenCalledTimes(1);
    expect(onMcTest).toHaveBeenCalledTimes(1);
    expect(onMcEdit).toHaveBeenCalledTimes(1);
    expect(onMcDelete).toHaveBeenCalledTimes(1);
    expect(onEmToggle).toHaveBeenCalledTimes(1);
    expect(onEmTest).toHaveBeenCalledTimes(1);
    expect(onEmEdit).toHaveBeenCalledTimes(1);
    expect(onEmDelete).toHaveBeenCalledTimes(1);
    expect(onWhToggle).toHaveBeenCalledTimes(1);
    expect(onWhEdit).toHaveBeenCalledTimes(1);
    expect(onWhDelete).toHaveBeenCalledTimes(1);
  });

  it('supports active/cancelling task jobs, error status, and cancel flow on mobile', async () => {
    const cancelSpy = vi.spyOn(authApi, 'cancelJob').mockResolvedValue({ ok: true });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    const account = makeAccount();
    const drive = makeDrive();

    const runningTask = makeTask({ id: 'task-run', name: 'Running Sync' });
    const cancellingTask = makeTask({ id: 'task-cancel', name: 'Cancelling Sync' });
    const erroredTask = makeTask({
      id: 'task-err',
      name: 'Failed Sync',
      last_status: '同步失败：403 Forbidden',
      last_run_at: '2026-01-02T08:30:00Z',
    });

    const activeJobs: ActiveJob[] = [
      {
        id: 'job-run-1',
        kind: 'task_sync',
        target_id: 'task-run',
        target_name: 'Running Sync',
        action_label: '全量对齐',
        phase: '扫描目录 42/100',
        processed: 42,
        total: 100,
        started_at: '2026-01-02T08:00:00Z',
        state: 'running',
        can_cancel: true,
      },
      {
        id: 'job-cancel-1',
        kind: 'task_sync',
        target_id: 'task-cancel',
        target_name: 'Cancelling Sync',
        action_label: '树同步',
        phase: '等待批次收尾',
        processed: 80,
        total: 100,
        started_at: '2026-01-02T08:00:00Z',
        state: 'cancelling',
        can_cancel: true,
      },
    ];

    try {
      render(
        <ConfirmProvider>
          <TasksListProvider
            value={{
              tasks: [runningTask, cancellingTask, erroredTask],
              filtered: [runningTask, cancellingTask, erroredTask],
              drives: [drive],
              pools: [],
              accounts: [account],
              activeJobs,
              kw: '',
              statusFilter: 'all',
              driveFilter: '',
              runningTaskId: '',
              runningLabel: '',
              syncingAll: false,
              onKwChange: vi.fn(),
              onStatusFilterChange: vi.fn(),
              onDriveFilterChange: vi.fn(),
              onCreateNew: vi.fn(),
              onEditTask: vi.fn(),
              onCloneTask: vi.fn(),
              onRunTask: vi.fn(),
            }}
          >
            <TasksListTable />
          </TasksListProvider>
        </ConfirmProvider>
      );

      const runningCard = screen.getByTestId('task-mobile-card-task-run');
      expect(within(runningCard).getByText('全量对齐')).toBeInTheDocument();
      expect(within(runningCard).getByText(/扫描目录 42\/100/)).toBeInTheDocument();

      const cancelBtn = within(runningCard).getByRole('button', { name: /停止/ });
      expect(cancelBtn.className).toContain('min-h-[44px]');
      expect(cancelBtn.className).toContain('min-w-[44px]');
      fireEvent.click(cancelBtn);

      fireEvent.click(await screen.findByRole('button', { name: '确认停止' }));
      await waitFor(() => {
        expect(cancelSpy).toHaveBeenCalledWith('job-run-1');
      });
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'info', text: '正在安全停止「Running Sync」...' })
      );
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);

      const cancellingCard = screen.getByTestId('task-mobile-card-task-cancel');
      expect(within(cancellingCard).getByText('停止中')).toBeInTheDocument();
      expect(within(cancellingCard).getByText(/等待批次收尾/)).toBeInTheDocument();
      expect(
        within(cancellingCard).queryByRole('button', { name: /停止/ })
      ).not.toBeInTheDocument();

      const erroredCard = screen.getByTestId('task-mobile-card-task-err');
      expect(within(erroredCard).getByText('同步失败：403 Forbidden')).toBeInTheDocument();
      expect(
        within(erroredCard).getByText(new Date('2026-01-02T08:30:00Z').toLocaleString())
      ).toBeInTheDocument();
    } finally {
      cancelSpy.mockRestore();
      registerJobPollTrigger(() => {});
    }
  });

  it('renders live active and pending drive sync progress on mobile cards', () => {
    const account = makeAccount();
    const activeDrive = makeDrive({ drive_id: 'drv-active', drive_name: 'Active Drive' });
    const pendingDrive = makeDrive({ drive_id: 'drv-pending', drive_name: 'Pending Drive' });
    const fetchedAt = Date.now();
    const activeJob: ActiveJob = {
      id: 'job-drv-1',
      kind: 'tree_pull',
      target_id: 'drv-active',
      target_name: 'Active Drive',
      action_label: '全量拉取',
      phase: '拉取目录树分页 12',
      processed: 1200,
      total: 2400,
      started_at: new Date(fetchedAt - 35_000).toISOString(),
      elapsed_seconds: 35,
      state: 'running',
      can_pause: true,
      can_cancel: true,
    };

    render(
      <DrivesListTable
        drives={[activeDrive, pendingDrive]}
        accounts={[account]}
        pools={[]}
        driveJobById={new Map([['drv-active', activeJob]])}
        pendingJobs={{ 'drv-pending': { label: '增量同步', startedAt: fetchedAt } }}
        jobsFetchedAt={fetchedAt}
        actions={{
          onBrowse: vi.fn(),
          onFullTreePull: vi.fn().mockResolvedValue(undefined),
          onIncrementalSync: vi.fn().mockResolvedValue(undefined),
          onToggleWatch: vi.fn().mockResolvedValue(undefined),
          onLoadDuplicates: vi.fn(),
          onEditDrive: vi.fn(),
          onDeleteDrive: vi.fn().mockResolvedValue(undefined),
          onControlJob: vi.fn().mockResolvedValue(undefined),
        }}
      />
    );

    const activeCard = screen.getByTestId('drive-mobile-card-drv-active');
    expect(within(activeCard).getByText('1,200')).toBeInTheDocument();
    expect(within(activeCard).getByText(/~2,400/)).toBeInTheDocument();
    expect(within(activeCard).getByRole('progressbar')).toHaveAttribute('aria-valuenow', '50');
    expect(within(activeCard).getByText('拉取目录树分页 12')).toBeInTheDocument();
    expect(within(activeCard).getByText('00:35')).toBeInTheDocument();

    const pendingCard = screen.getByTestId('drive-mobile-card-drv-pending');
    expect(within(pendingCard).getByRole('status')).toHaveTextContent('正在启动增量同步...');
  });

  it('renders all four non-STRM batch change badges on mobile execution cards', () => {
    render(
      <ExecutionBatchesTab
        panelId="p-batch-non-strm"
        labelledBy="t-batch-non-strm"
        historyCount={1}
        filteredHistory={[
          [
            '2026-01-03T00:00:00Z',
            {
              task_id: 'task-meta',
              task_name: 'Meta Only Sync',
              mode: 'incremental_api',
              dry_run: false,
              duration_ms: 420,
              strm_created: 0,
              strm_updated: 0,
              strm_deleted: 0,
              folders_fast_deleted: 2,
              meta_downloaded: 5,
              meta_uploaded: 0,
              meta_deleted_or_gc: 3,
              duplicate_siblings_spared: 4,
              wash_upgrades_refreshed: 0,
              circuit_breaker_triggered: false,
              pending_approval_id: '',
              errors: [],
              sample_actions: [],
            },
          ],
        ]}
        taskNames={['Meta Only Sync']}
        taskFilter="ALL"
        modeFilter="ALL"
        onlyEffective={false}
        onTaskFilterChange={vi.fn()}
        onModeFilterChange={vi.fn()}
        onOnlyEffectiveChange={vi.fn()}
        onSelectDetail={vi.fn()}
      />
    );

    expect(screen.getByText('整目录×2')).toBeInTheDocument();
    expect(screen.getByText('元数据 +5')).toBeInTheDocument();
    expect(screen.getByText('GC 3')).toBeInTheDocument();
    expect(screen.getByText('同名保护×4')).toBeInTheDocument();
    expect(screen.queryByText('无变更')).not.toBeInTheDocument();
  });

  it('virtualizes FilePaneTable mobile rows and supports 44px modified_time sorting', () => {
    const toggleSort = vi.fn();
    const entries = Array.from({ length: 120 }, (_, i) =>
      makeFmEntry({
        id: `/data/strm/Episode-${i}.mkv`,
        name: `Episode-${i}.mkv`,
        path: `/data/strm/Episode-${i}.mkv`,
        size: (i + 1) * 1024,
        modified_time: 1700000000 + i * 60,
      })
    );

    const ctrl = {
      paneId: 'left',
      compact: false,
      dragPayload: null,
      searchInput: '',
      deferredSearchInput: '',
      activeMedium: makeMedium(),
      isMissingRoot: false,
      initializingRoot: false,
      handleInitMissingRoot: vi.fn().mockResolvedValue(undefined),
      onOpenAddRoot: vi.fn(),
      refreshCurrent: vi.fn().mockResolvedValue(undefined),
      listing: {
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        read_only: false,
        live: false,
        breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
        entries,
      },
      loading: false,
      error: '',
      selectedIds: new Set<string>(),
      selectedItems: [],
      entryCounts: { total: entries.length, folders: 0, files: entries.length },
      globalResults: null,
      sortKey: 'name',
      sortAsc: true,
      busyAction: false,
      displayedEntries: entries,
      kindFilter: 'all',
      readOnly: false,
      isGdrive: false,
      toggleSort,
      toggleSelectAll: vi.fn(),
      handleRowSelect: vi.fn(),
      handleStartRename: vi.fn(),
      handleOpenEntry: vi.fn(),
      handleDelete: vi.fn().mockResolvedValue(undefined),
      handleDownloadDirect: vi.fn().mockResolvedValue(undefined),
      ctxMenu: null,
      closeContextMenu: vi.fn(),
      openRowContextMenu: vi.fn(),
      openBlankContextMenu: vi.fn(),
      openRowContextMenuFromElement: vi.fn(),
      openBlankContextMenuFromElement: vi.fn(),
      dropHighlight: null,
      clearDropHighlightForKey: vi.fn(),
      handleRowDragStart: vi.fn(),
      handleRowDragEnd: vi.fn(),
      handleDragOverTarget: vi.fn(),
      handleDropOnTarget: vi.fn(),
    } as unknown as FilePaneController;

    const { container } = render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneTable />
      </FilePaneProvider>
    );

    const renderedRows = container.querySelectorAll('[data-index]');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(entries.length);

    const nameSortBtn = screen.getByRole('button', { name: '名称' });
    const sizeSortBtn = screen.getByRole('button', { name: '大小' });
    const modifiedSortBtn = screen.getByRole('button', { name: '修改时间' });

    for (const btn of [nameSortBtn, sizeSortBtn, modifiedSortBtn]) {
      expect(btn.className).toContain('min-h-[44px]');
      expect(btn.className).toContain('min-w-[44px]');
    }

    fireEvent.click(modifiedSortBtn);
    expect(toggleSort).toHaveBeenCalledWith('modified_time');
  });

  it('mounts App safely when matchMedia is absent or uses legacy addListener/removeListener', async () => {
    installFetchRouter({
      'GET /api/overview': () => makeOverview(),
      'GET /api/config': () =>
        makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } }),
      'GET /api/accounts': () => [makeAccount()],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [makeDrive()],
      'GET /api/tasks': () => [makeTask()],
      'GET /api/approvals': () => [],
      'GET /api/logs': () => [],
      'GET /api/jobs/active': () => [],
      'GET /api/dashboard/media': () => ({
        emby_summaries: [],
        recent_added: [],
        recent_deleted: [],
        generated_at: '2026-01-01T00:00:00Z',
      }),
    });

    const listeners = new Map<string, Set<() => void>>();
    const legacyMqlByQuery = new Map<
      string,
      {
        matches: boolean;
        addListener: ReturnType<typeof vi.fn>;
        removeListener: ReturnType<typeof vi.fn>;
      }
    >();

    window.matchMedia = vi.fn().mockImplementation((query: string) => {
      const existing = legacyMqlByQuery.get(query);
      if (existing) return existing;
      const set = new Set<() => void>();
      listeners.set(query, set);
      const mql = {
        matches: false,
        media: query,
        addListener: vi.fn((cb: () => void) => set.add(cb)),
        removeListener: vi.fn((cb: () => void) => set.delete(cb)),
      };
      legacyMqlByQuery.set(query, mql);
      return mql;
    }) as unknown as typeof window.matchMedia;

    const { unmount } = render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '打开导航菜单' })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: '打开导航菜单' }));
    expect(document.getElementById('mobile-nav-drawer')).toBeInTheDocument();

    const desktopQuery = '(min-width: 1024px)';
    const desktopMql = legacyMqlByQuery.get(desktopQuery);
    expect(desktopMql?.addListener).toHaveBeenCalled();

    act(() => {
      if (desktopMql) desktopMql.matches = true;
      for (const cb of listeners.get(desktopQuery) ?? []) {
        cb();
      }
    });
    await waitFor(() => {
      expect(document.getElementById('mobile-nav-drawer')).not.toBeInTheDocument();
    });

    unmount();
    expect(desktopMql?.removeListener).toHaveBeenCalled();

    window.matchMedia = undefined as unknown as typeof window.matchMedia;
    const second = render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '打开导航菜单' })).toBeInTheDocument();
    });
    second.unmount();
  });

  it('restores desktop metadata parity in TaskMobileCard with strm_sub_dir, pool, concurrency, and disabled dimming', () => {
    const account = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const sa2 = makeAccount({ id: 'sa-2', name: 'SA 2', auth_type: 'service_account' });
    const sa3 = makeAccount({ id: 'sa-3', name: 'SA 3', auth_type: 'service_account' });
    const drive = makeDrive({
      drive_id: 'drv-1',
      drive_name: 'Anime Drive',
      account_id: 'acc-1',
      pool_id: 'pool-1',
    });
    const pool = {
      id: 'pool-1',
      name: 'SA Turbo Pool',
      account_ids: ['acc-1', 'sa-2', 'sa-3'],
      strategy: 'round_robin' as const,
      max_concurrency: 6,
      cooldown_base_secs: 60,
      created_at: '2026-01-01T00:00:00Z',
      description: '',
    };
    const enabledTask = makeTask({
      id: 'task-sub',
      name: 'Anime Library',
      enabled: true,
      drive_id: 'drv-1',
      strm_output_dir: '/data/strm/base',
      download_missing_meta: true,
      num_threads: 8,
      folder_mappings: [
        {
          cloud_path: '/Anime/2026',
          cloud_folder_id: 'f-1',
          strm_sub_dir: '2026-Seasonal',
          local_mount_path: '/mnt/gd/Anime/2026',
        },
      ],
    });
    const disabledStrmOnlyTask = makeTask({
      id: 'task-disabled',
      name: 'Paused STRM Only',
      enabled: false,
      drive_id: 'drv-1',
      strm_output_dir: '/data/strm/archive',
      download_missing_meta: false,
      folder_mappings: [],
    });

    render(
      <ConfirmProvider>
        <TasksListProvider
          value={{
            tasks: [enabledTask, disabledStrmOnlyTask],
            filtered: [enabledTask, disabledStrmOnlyTask],
            drives: [drive],
            pools: [pool],
            accounts: [account, sa2, sa3],
            activeJobs: [],
            kw: '',
            statusFilter: 'all',
            driveFilter: '',
            runningTaskId: '',
            runningLabel: '',
            syncingAll: false,
            onKwChange: vi.fn(),
            onStatusFilterChange: vi.fn(),
            onDriveFilterChange: vi.fn(),
            onCreateNew: vi.fn(),
            onEditTask: vi.fn(),
            onCloneTask: vi.fn(),
            onRunTask: vi.fn(),
          }}
        >
          <TasksListTable />
        </TasksListProvider>
      </ConfirmProvider>
    );

    const enabledCard = screen.getByTestId('task-mobile-card-task-sub');
    expect(within(enabledCard).getByText('Anime Library')).toHaveClass('text-ink-primary');
    expect(within(enabledCard).getByText('SA Turbo Pool (3)')).toBeInTheDocument();
    expect(within(enabledCard).getByText('手动 8 流')).toBeInTheDocument();
    expect(within(enabledCard).getByText('/Anime/2026')).toBeInTheDocument();
    expect(within(enabledCard).getByText(/2026-Seasonal/)).toBeInTheDocument();
    expect(within(enabledCard).getByText('→ /data/strm/base')).toBeInTheDocument();

    const disabledCard = screen.getByTestId('task-mobile-card-task-disabled');
    expect(within(disabledCard).getByText('Paused STRM Only')).toHaveClass('text-ink-muted');
    expect(within(disabledCard).getByText('仅 STRM')).toBeInTheDocument();
    expect(within(disabledCard).getByText('→ /data/strm/archive')).toBeInTheDocument();
  });

  it('renders watchAccountName, carrierBadge, and wrapped active-job controls on DriveMobileCard', () => {
    const mainAcc = makeAccount({ id: 'acc-1', name: 'Main OAuth' });
    const watchAcc = makeAccount({ id: 'acc-watch', name: 'Webhook Watcher' });
    const drive = makeDrive({
      drive_id: 'drv-watch',
      drive_name: 'Ultra Long Shared Media Drive Name',
      account_id: 'acc-1',
      pool_id: 'pool-1',
      watch_account_id: 'acc-watch',
    });
    const pool = {
      id: 'pool-1',
      name: 'SA Fleet',
      account_ids: ['acc-1', 'sa-2'],
      strategy: 'round_robin' as const,
      max_concurrency: 4,
      cooldown_base_secs: 60,
      created_at: '2026-01-01T00:00:00Z',
      description: '',
    };
    const activeJob: ActiveJob = {
      id: 'job-drv-watch',
      kind: 'tree_pull',
      target_id: 'drv-watch',
      target_name: drive.drive_name,
      action_label: '全量拉取',
      phase: '扫描中',
      processed: 50,
      total: 100,
      started_at: '2026-01-01T00:00:00Z',
      state: 'running',
      can_pause: true,
      can_cancel: true,
    };

    const onControlJob = vi.fn().mockResolvedValue(undefined);
    render(
      <DrivesListTable
        drives={[drive]}
        accounts={[mainAcc, watchAcc]}
        pools={[pool]}
        driveJobById={new Map([['drv-watch', activeJob]])}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={{
          onBrowse: vi.fn(),
          onFullTreePull: vi.fn().mockResolvedValue(undefined),
          onIncrementalSync: vi.fn().mockResolvedValue(undefined),
          onToggleWatch: vi.fn().mockResolvedValue(undefined),
          onLoadDuplicates: vi.fn(),
          onEditDrive: vi.fn(),
          onDeleteDrive: vi.fn().mockResolvedValue(undefined),
          onControlJob,
        }}
      />
    );

    const card = screen.getByTestId('drive-mobile-card-drv-watch');
    expect(within(card).getByText('Push：Webhook Watcher')).toBeInTheDocument();
    expect(within(card).getByText(/SA Fleet/)).toBeInTheDocument();
    const pauseBtn = within(card).getByRole('button', { name: /暂停/ });
    const cancelBtn = within(card).getByRole('button', { name: /停止/ });
    expect(pauseBtn).toBeInTheDocument();
    expect(cancelBtn).toBeInTheDocument();

    fireEvent.click(pauseBtn);
    expect(onControlJob).toHaveBeenCalledWith(activeJob, 'pause');
    fireEvent.click(cancelBtn);
    expect(onControlJob).toHaveBeenCalledWith(activeJob, 'cancel');
  });

  it('renders mobile loading skeletons and supports single-trigger card/button detail open in ExecutionBatchesTab', () => {
    const onSelectDetail = vi.fn();
    const batchEntry: [string, Parameters<typeof ExecutionBatchesTab>[0]['filteredHistory'][0][1]] =
      [
        '2026-01-04T00:00:00Z',
        {
          task_id: 'task-1',
          task_name: 'Nightly Movies',
          mode: 'full_tree',
          dry_run: false,
          duration_ms: 850,
          strm_created: 2,
          strm_updated: 0,
          strm_deleted: 0,
          folders_fast_deleted: 0,
          meta_downloaded: 0,
          meta_uploaded: 0,
          meta_deleted_or_gc: 0,
          duplicate_siblings_spared: 0,
          wash_upgrades_refreshed: 0,
          circuit_breaker_triggered: false,
          pending_approval_id: '',
          errors: [],
          sample_actions: ['+ /Movies/Demo.strm'],
        },
      ];

    const { rerender } = render(
      <ExecutionBatchesTab
        panelId="p-batch-load"
        labelledBy="t-batch-load"
        loading
        historyCount={0}
        filteredHistory={[]}
        taskNames={[]}
        taskFilter="ALL"
        modeFilter="ALL"
        onlyEffective={false}
        onTaskFilterChange={vi.fn()}
        onModeFilterChange={vi.fn()}
        onOnlyEffectiveChange={vi.fn()}
        onSelectDetail={onSelectDetail}
      />
    );

    const statusRegions = screen.getAllByRole('status');
    const statusRegion = statusRegions.find((el) => el.getAttribute('aria-busy') === 'true');
    expect(statusRegion).toBeDefined();
    expect(statusRegion).toHaveTextContent('加载执行记录...');
    expect(statusRegion!.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    const liveFilterRegion = statusRegions.find((el) => el.getAttribute('aria-busy') !== 'true');
    expect(liveFilterRegion).toHaveTextContent('');

    rerender(
      <ExecutionBatchesTab
        panelId="p-batch-load"
        labelledBy="t-batch-load"
        loading={false}
        historyCount={1}
        filteredHistory={[batchEntry]}
        taskNames={['Nightly Movies']}
        taskFilter="ALL"
        modeFilter="ALL"
        onlyEffective={false}
        onTaskFilterChange={vi.fn()}
        onModeFilterChange={vi.fn()}
        onOnlyEffectiveChange={vi.fn()}
        onSelectDetail={onSelectDetail}
      />
    );

    const card = screen.getByTestId('batch-mobile-card-0');
    fireEvent.click(card);
    expect(onSelectDetail).toHaveBeenCalledTimes(1);

    fireEvent.click(within(card).getByRole('button', { name: 'Nightly Movies' }));
    expect(onSelectDetail).toHaveBeenCalledTimes(2);

    fireEvent.click(within(card).getByRole('button', { name: /执行明细/ }));
    expect(onSelectDetail).toHaveBeenCalledTimes(3);
  });

  it('enforces 44px mobile touch targets, aria-expanded toggle, and wrapping toolbar on AccountPoolTab', () => {
    const account = makeAccount();
    const pool = makePool({ id: 'pool-mob', name: 'Mobile Pool', account_ids: [account.id] });

    render(
      <ConfirmProvider>
        <AccountPoolTab accounts={[account]} pools={[pool]} healthList={[]} />
      </ConfirmProvider>
    );

    const collapseBtn = screen.getByRole('button', { name: /全部折叠/ });
    const refreshBtn = screen.getByRole('button', { name: /刷新状态/ });
    const createBtn = screen.getByRole('button', { name: /新建号池/ });

    expect(collapseBtn).toHaveAttribute('aria-expanded', 'true');
    expect(collapseBtn.parentElement).toHaveClass('flex-wrap');

    for (const btn of [collapseBtn, refreshBtn, createBtn]) {
      expect(btn.className).toContain('max-lg:min-h-[44px]');
      expect(btn.className).toContain('max-lg:min-w-[44px]');
    }

    fireEvent.click(collapseBtn);
    expect(screen.getByRole('button', { name: /全部展开/ })).toHaveAttribute(
      'aria-expanded',
      'false'
    );
  });

  it('closes App mobile navigation drawer via Escape and renders empty states for drives and tasks on mobile', async () => {
    installFetchRouter({
      'GET /api/overview': () => makeOverview(),
      'GET /api/config': () =>
        makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } }),
      'GET /api/accounts': () => [],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/logs': () => [],
      'GET /api/jobs/active': () => [],
      'GET /api/dashboard/media': () => ({
        emby_summaries: [],
        recent_added: [],
        recent_deleted: [],
        generated_at: '2026-01-01T00:00:00Z',
      }),
    });

    const appView = render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    const openMenuBtn = await screen.findByRole('button', { name: '打开导航菜单' });
    expect(openMenuBtn).toHaveAttribute('aria-expanded', 'false');

    fireEvent.click(openMenuBtn);
    expect(document.getElementById('mobile-nav-drawer')).toBeInTheDocument();
    expect(openMenuBtn).toHaveAttribute('aria-expanded', 'true');

    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => {
      expect(document.getElementById('mobile-nav-drawer')).not.toBeInTheDocument();
    });
    expect(openMenuBtn).toHaveAttribute('aria-expanded', 'false');
    appView.unmount();

    render(
      <ConfirmProvider>
        <DrivesListTable
          drives={[]}
          accounts={[]}
          pools={[]}
          driveJobById={new Map()}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          actions={{
            onBrowse: vi.fn(),
            onFullTreePull: vi.fn().mockResolvedValue(undefined),
            onIncrementalSync: vi.fn().mockResolvedValue(undefined),
            onToggleWatch: vi.fn().mockResolvedValue(undefined),
            onLoadDuplicates: vi.fn(),
            onEditDrive: vi.fn(),
            onDeleteDrive: vi.fn().mockResolvedValue(undefined),
            onControlJob: vi.fn().mockResolvedValue(undefined),
          }}
        />
        <TasksListProvider
          value={{
            tasks: [],
            filtered: [],
            drives: [],
            pools: [],
            accounts: [],
            activeJobs: [],
            kw: '',
            statusFilter: 'all',
            driveFilter: '',
            runningTaskId: '',
            runningLabel: '',
            syncingAll: false,
            onKwChange: vi.fn(),
            onStatusFilterChange: vi.fn(),
            onDriveFilterChange: vi.fn(),
            onCreateNew: vi.fn(),
            onEditTask: vi.fn(),
            onCloneTask: vi.fn(),
            onRunTask: vi.fn(),
          }}
        >
          <TasksListTable />
        </TasksListProvider>
      </ConfirmProvider>
    );

    expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();
    expect(screen.getByText('暂无匹配的同步任务')).toBeInTheDocument();
  });

  it('renders dead status reason and oauth personal-drive actions on AccountMobileCard', async () => {
    const user = userEvent.setup();
    const onAddPersonalDrive = vi.fn().mockResolvedValue(undefined);
    const oauthAccount = makeAccount({
      id: 'acc-oauth-dead',
      name: 'Expired OAuth',
      auth_type: 'oauth',
    });

    const onResetHealth = vi.fn().mockResolvedValue(undefined);
    render(
      <ConfirmProvider>
        <AccountMobileCard
          account={oauthAccount}
          health={{
            account_id: oauthAccount.id,
            status: 'dead',
            inflight: 0,
            total_requests: 12,
            total_errors: 4,
            avg_latency_ms: 120,
            consecutive_failures: 4,
            cooldown_remaining_secs: 0,
            dead_reason: 'invalid_grant: token revoked',
            denied_drives: [],
          }}
          saChecked={false}
          isScanning={false}
          onToggleSa={vi.fn()}
          onResetHealth={onResetHealth}
          onScanDrives={vi.fn().mockResolvedValue(undefined)}
          onRemovePersonalDrive={vi.fn().mockResolvedValue(undefined)}
          onAddPersonalDrive={onAddPersonalDrive}
          onEdit={vi.fn()}
          onDirectCleanup={vi.fn()}
          onDelete={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('Expired OAuth')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    const deadBadge = screen.getByText('授权失效');
    expect(deadBadge).toHaveAttribute('title', 'invalid_grant: token revoked');
    fireEvent.click(screen.getByLabelText('重置冷却/异常状态'));
    expect(onResetHealth).toHaveBeenCalledWith(oauthAccount);

    await user.click(screen.getByRole('button', { name: '更多操作：Expired OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '挂载个人盘' }));
    expect(onAddPersonalDrive).toHaveBeenCalledWith(oauthAccount.id);
  });
});
