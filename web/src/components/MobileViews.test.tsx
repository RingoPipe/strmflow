import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { makeAccount, makeConfig, makeDrive, makeFmEntry, makeTask } from '../test/fixtures';
import { ConfirmProvider } from './UiPrimitives';
import { ServiceHealthTasksPanel } from './dashboard/ServiceHealthTasksPanel';
import { DrivesListTable } from './drives/list/DrivesListTable';
import { EmbyServersTable } from './emby-plugin/EmbyServersTable';
import { FilePaneMobileRow } from './file-manager/FilePaneRow';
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

  it('renders mobile cards for dashboard service health tasks', () => {
    const onNavigate = vi.fn();
    render(
      <ServiceHealthTasksPanel
        overview={null}
        config={makeConfig()}
        mediaData={null}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={onNavigate}
      />
    );
    fireEvent.click(screen.getByText('Movies Sync'));
    expect(onNavigate).toHaveBeenCalledWith('tasks');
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
});
