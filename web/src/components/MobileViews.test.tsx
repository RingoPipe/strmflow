import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import { makeAccount, makeDrive, makeFmEntry, makeMedium, makeTask } from '../test/fixtures';
import type { ActiveJob } from '../types';
import { ConfirmProvider } from './UiPrimitives';
import { DrivesListTable } from './drives/list/DrivesListTable';
import { EmbyServersTable } from './emby-plugin/EmbyServersTable';
import { FilePaneMobileRow } from './file-manager/FilePaneRow';
import { FilePaneTable } from './file-manager/FilePaneTable';
import type { FilePaneController } from './file-manager/hooks/useFilePaneState';
import { ExecutionBatchesTab } from './logs-center/ExecutionBatchesTab';
import { OutboundWebhooksTab } from './notify-pipelines/OutboundWebhooksTab';
import { AccountMobileCard } from './oauth-studio/AccountTableRow';
import { AlistTargetsTab } from './storage/AlistTargetsTab';
import { MountChecksTab } from './storage/MountChecksTab';
import { RcloneTargetsTab } from './storage/RcloneTargetsTab';
import { TasksListTable } from './tasks/TasksListTable';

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
        <TasksListTable
          tasks={[task]}
          filtered={[task]}
          drives={[drive]}
          pools={[]}
          accounts={[account]}
          activeJobs={[]}
          kw=""
          statusFilter="all"
          driveFilter=""
          runningTaskId=""
          runningLabel=""
          onKwChange={vi.fn()}
          onStatusFilterChange={vi.fn()}
          onDriveFilterChange={vi.fn()}
          onCreateNew={vi.fn()}
          onEditTask={vi.fn()}
          onCloneTask={vi.fn()}
          onRunTask={onRunTask}
          onRefreshAll={vi.fn().mockResolvedValue(undefined)}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    fireEvent.click(screen.getByLabelText('选择 Service Account SA Worker'));
    expect(onToggleSa).toHaveBeenCalledWith('sa-1', true);

    fireEvent.click(screen.getByLabelText('重置冷却/异常状态'));
    expect(onResetHealth).toHaveBeenCalledWith(account);

    fireEvent.click(screen.getByRole('button', { name: '编辑' }));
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
    const notify = vi.fn();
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
          <TasksListTable
            tasks={[runningTask, cancellingTask, erroredTask]}
            filtered={[runningTask, cancellingTask, erroredTask]}
            drives={[drive]}
            pools={[]}
            accounts={[account]}
            activeJobs={activeJobs}
            kw=""
            statusFilter="all"
            driveFilter=""
            runningTaskId=""
            runningLabel=""
            onKwChange={vi.fn()}
            onStatusFilterChange={vi.fn()}
            onDriveFilterChange={vi.fn()}
            onCreateNew={vi.fn()}
            onEditTask={vi.fn()}
            onCloneTask={vi.fn()}
            onRunTask={vi.fn()}
            onRefreshAll={vi.fn().mockResolvedValue(undefined)}
            onTriggerJobPoll={onTriggerJobPoll}
            notify={notify}
          />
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
      expect(notify).toHaveBeenCalledWith('info', '正在安全停止「Running Sync」...');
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

    const { container } = render(<FilePaneTable ctrl={ctrl} />);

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
});
