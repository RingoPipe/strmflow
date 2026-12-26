import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { registerJobPollTrigger } from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeDrive,
  makePool,
  makeTask,
} from '../../../test/fixtures';
import { TasksListTable } from '../TasksListTable';
import * as tasksListHelpers from './tasksListHelpers';
import { TasksListProvider } from './TasksListProvider';
import { type TasksListContextValue, useTasksListContext } from './tasksListContext';

function renderTable(overrides: Partial<TasksListContextValue> = {}) {
  const defaultTask = makeTask();
  const props: TasksListContextValue = {
    tasks: [defaultTask],
    filtered: [defaultTask],
    drives: [makeDrive()],
    pools: [],
    accounts: [makeAccount()],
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
    ...overrides,
  };

  const utils = render(
    <ConfirmProvider>
      <TasksListProvider value={props}>
        <TasksListTable />
      </TasksListProvider>
    </ConfirmProvider>
  );

  return {
    ...utils,
    props,
    rerenderWith: (patch: Partial<TasksListContextValue>) =>
      utils.rerender(
        <ConfirmProvider>
          <TasksListProvider value={{ ...props, ...patch }}>
            <TasksListTable />
          </TasksListProvider>
        </ConfirmProvider>
      ),
  };
}

describe('TasksListTable', () => {
  it('renders empty state when filtered list is empty and wires toolbar controls', async () => {
    const user = userEvent.setup();
    const tasks = [makeTask({ id: 't1', enabled: true }), makeTask({ id: 't2', enabled: false })];
    const { props } = renderTable({ tasks, filtered: [] });

    expect(screen.getByText('暂无匹配的同步任务')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '全部 (2)' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '启用 (1)' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '停用 (1)' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '启用 (1)' }));
    expect(props.onStatusFilterChange).toHaveBeenCalledWith('on');

    await user.selectOptions(screen.getByLabelText('按网盘筛选'), 'drv-1');
    expect(props.onDriveFilterChange).toHaveBeenCalledWith('drv-1');

    await user.type(screen.getByLabelText('搜索任务名或输出路径'), 'M');
    expect(props.onKwChange).toHaveBeenCalledWith('M');

    await user.click(screen.getByRole('button', { name: /新建任务/ }));
    expect(props.onCreateNew).toHaveBeenCalledTimes(1);
  });

  it('renders source badges, truncated mappings, mode/schedule, and last status', () => {
    const pool = makePool({ id: 'pool-1', name: 'Fast Pool', account_ids: ['sa-1', 'sa-2'] });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Cinema Drive', pool_id: 'pool-1' });
    const accounts = [
      makeAccount({ id: 'sa-1', auth_type: 'service_account' }),
      makeAccount({ id: 'sa-2', auth_type: 'service_account' }),
    ];
    const task = makeTask({
      id: 'task-1',
      name: 'Cinema Library',
      drive_id: 'drv-1',
      download_missing_meta: false,
      strm_mode: 'local',
      realtime_webhook_enabled: false,
      poll_interval_seconds: 0,
      last_status: '最近同步成功',
      last_run_at: '2026-01-01T12:00:00Z',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: 'movies',
          local_mount_path: '',
        },
        { cloud_path: '/TV', cloud_folder_id: 'f2', strm_sub_dir: '', local_mount_path: '' },
        { cloud_path: '/Anime', cloud_folder_id: 'f3', strm_sub_dir: '', local_mount_path: '' },
      ],
    });

    renderTable({ tasks: [task], filtered: [task], drives: [drive], pools: [pool], accounts });

    const table = screen.getByRole('table');
    expect(within(table).getByText('Cinema Library')).toBeInTheDocument();
    expect(within(table).getByText('Cinema Drive')).toBeInTheDocument();
    expect(screen.getByText('Fast Pool (2)')).toBeInTheDocument();
    expect(screen.getByText('仅 STRM')).toBeInTheDocument();
    expect(screen.getByText('/Movies')).toBeInTheDocument();
    expect(screen.getByText('→ movies')).toBeInTheDocument();
    expect(screen.getByText('/TV')).toBeInTheDocument();
    expect(screen.getByText('+1')).toBeInTheDocument();
    expect(screen.getByText('本地路径')).toBeInTheDocument();
    expect(screen.getByText('手动触发')).toBeInTheDocument();
    expect(screen.getByText('最近同步成功')).toBeInTheDocument();
  });

  it('toggles enabled switch, runs sync modes, toggles dry-run menu, and edits/clones/deletes task', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-7', name: 'TV Shows', enabled: true });
    const calls = installFetchRouter({
      'PUT /api/tasks/task-7': (req) => req.body,
      'DELETE /api/tasks/task-7': () => ({ ok: true }),
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
    });

    const { props } = renderTable({ tasks: [task], filtered: [task] });

    // Toggle enabled switch
    await user.click(screen.getByRole('switch', { name: '启用任务 TV Shows' }));
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/tasks/task-7')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(1);
    });
    const putCall = calls.find((c) => c.method === 'PUT' && c.url === '/api/tasks/task-7')!;
    expect(putCall.body.enabled).toBe(false);

    // Trigger sync actions
    await user.click(screen.getByRole('button', { name: '树同步' }));
    expect(props.onRunTask).toHaveBeenCalledWith(task, 'full_tree', false);

    await user.click(screen.getByRole('button', { name: '更多任务操作：TV Shows' }));
    await user.click(await screen.findByRole('menuitem', { name: '增量同步（拉取最新变更）' }));
    expect(props.onRunTask).toHaveBeenCalledWith(task, 'incremental_api', false);

    await user.click(screen.getByRole('button', { name: '更多任务操作：TV Shows' }));
    await user.click(await screen.findByRole('menuitem', { name: '扫描本地挂载目录' }));
    expect(props.onRunTask).toHaveBeenCalledWith(task, 'full_local', false);

    // Open row action menu and trigger a dry-run mode
    const moreBtn = screen.getByRole('button', { name: '更多任务操作：TV Shows' });
    await user.click(moreBtn);
    await user.click(await screen.findByRole('menuitem', { name: '演练：树同步（不落盘）' }));
    expect(props.onRunTask).toHaveBeenCalledWith(task, 'full_tree', true);

    // Edit and clone actions
    await user.click(moreBtn);
    await user.click(await screen.findByRole('menuitem', { name: '编辑任务配置' }));
    expect(props.onEditTask).toHaveBeenCalledWith(task);

    await user.click(moreBtn);
    await user.click(await screen.findByRole('menuitem', { name: '克隆任务' }));
    expect(props.onCloneTask).toHaveBeenCalledWith(task);

    // Delete task with confirmation dialog
    await user.click(moreBtn);
    await user.click(await screen.findByRole('menuitem', { name: '删除任务' }));
    expect(screen.getByText('确认删除任务「TV Shows」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认删除' }));

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'DELETE' && c.url === '/api/tasks/task-7')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(2);
    });
  });

  it('applies responsive scroll-padding-right on the table scroll wrapper for sticky actions', () => {
    const task = makeTask({ id: 'task-9', name: 'Scroll Padding Task' });
    renderTable({
      tasks: [task],
      filtered: [task],
    });

    const scrollWrapper = screen.getByRole('table').parentElement;
    expect(scrollWrapper).toHaveClass('overflow-x-auto', 'md:scroll-pr-96');
  });

  it('disables run controls during an active job and supports cancelling with confirmation', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-busy', name: 'Busy Task' });
    const activeJob: ActiveJob = {
      id: 'job-99',
      kind: 'task_sync',
      target_id: 'task-busy',
      target_name: 'Busy Task',
      action_label: '树同步',
      phase: '写入 STRM',
      processed: 5,
      total: 10,
      started_at: '2026-01-01T00:00:00Z',
      state: 'running',
      can_cancel: true,
    };

    const calls = installFetchRouter({
      'POST /api/jobs/job-99/cancel': () => ({ ok: true }),
    });

    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    renderTable({
      tasks: [task],
      filtered: [task],
      activeJobs: [activeJob],
    });

    expect(screen.getByText(/写入 STRM/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '树同步' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多任务操作：Busy Task' }));
    expect(
      await screen.findByRole('menuitem', { name: '增量同步（拉取最新变更）' })
    ).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('menuitem', { name: '扫描本地挂载目录' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '演练：树同步（不落盘）' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: /停止/ }));
    expect(screen.getByText('停止同步任务')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认停止' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].method).toBe('POST');
    expect(calls[0].url).toBe('/api/jobs/job-99/cancel');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '正在安全停止「Busy Task」...' })
    );
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
  });

  it('shows cancelling state without cancel button when active job is cancelling', () => {
    const task = makeTask({ id: 'task-cancelling', name: 'Cancelling Task' });
    const activeJob: ActiveJob = {
      id: 'job-100',
      kind: 'task_sync',
      target_id: 'task-cancelling',
      target_name: 'Cancelling Task',
      action_label: '树同步',
      phase: '',
      processed: 5,
      total: 10,
      started_at: '2026-01-01T00:00:00Z',
      state: 'cancelling',
      can_cancel: true,
    };

    renderTable({
      tasks: [task],
      filtered: [task],
      activeJobs: [activeJob],
    });

    expect(screen.getByText('停止中')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /停止/ })).not.toBeInTheDocument();
  });

  it('memoizes static lookup indexes across activeJobs poll re-renders', () => {
    const task = makeTask({ id: 'task-poll', name: 'Polling Task', drive_id: 'drv-1' });
    const drives = [makeDrive({ drive_id: 'drv-1', pool_id: 'pool-1' })];
    const pools = [makePool({ id: 'pool-1', name: 'Fast Pool', account_ids: ['acc-1'] })];
    const accounts = [makeAccount({ id: 'acc-1' })];

    const staticSpy = vi.spyOn(tasksListHelpers, 'buildTaskListStaticIndexes');
    const jobSpy = vi.spyOn(tasksListHelpers, 'buildTaskListJobIndexes');

    try {
      const jobTick1: ActiveJob = {
        id: 'job-poll',
        kind: 'task_sync',
        target_id: 'task-poll',
        target_name: 'Polling Task',
        action_label: '树同步',
        phase: '阶段一',
        processed: 10,
        total: 100,
        started_at: '2026-01-01T00:00:00Z',
        state: 'running',
        can_cancel: true,
      };
      const jobTick2: ActiveJob = { ...jobTick1, phase: '阶段二', processed: 60 };

      const { rerenderWith } = renderTable({
        tasks: [task],
        filtered: [task],
        drives,
        pools,
        accounts,
        activeJobs: [jobTick1],
      });

      expect(staticSpy).toHaveBeenCalledTimes(1);
      expect(jobSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText(/阶段一/)).toBeInTheDocument();

      rerenderWith({ activeJobs: [jobTick2] });

      expect(staticSpy).toHaveBeenCalledTimes(1);
      expect(jobSpy).toHaveBeenCalledTimes(2);
      expect(screen.getByText(/阶段二/)).toBeInTheDocument();
    } finally {
      vi.restoreAllMocks();
    }
  });

  it('catches toggle and delete API failures and reports error toasts via notify', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-err', name: 'Failing Task', enabled: true });
    installFetchRouter({
      'PUT /api/tasks/task-err': () => jsonResponse({ error: '更新任务状态失败' }, 500),
      'DELETE /api/tasks/task-err': () => jsonResponse({ error: '删除任务失败' }, 500),
    });

    renderTable({ tasks: [task], filtered: [task] });

    await user.click(screen.getByRole('switch', { name: '启用任务 Failing Task' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '更新任务状态失败' })
      );
    });

    await user.click(screen.getByRole('button', { name: '更多任务操作：Failing Task' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除任务' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '删除任务失败' })
      );
    });
  });

  it('exposes local run actions and counts per-mapping local mount tasks accurately', async () => {
    const user = userEvent.setup();
    const pureLocalPerMapping = makeTask({
      id: 'task-local-map',
      name: 'Per-Mapping Local',
      drive_id: '',
      local_mount_root: '',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: '',
          strm_sub_dir: 'movies',
          local_mount_path: '/mnt/rclone/movies',
        },
      ],
    });
    const driveBackedPerMapping = makeTask({
      id: 'task-drive-map',
      name: 'Per-Mapping Hybrid',
      drive_id: 'drv-1',
      local_mount_root: '   ',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: 'movies',
          local_mount_path: '',
        },
        {
          cloud_path: '/TV',
          cloud_folder_id: 'f2',
          strm_sub_dir: 'tv',
          local_mount_path: '/mnt/rclone/tv',
        },
      ],
    });
    const cloudOnlyWhitespace = makeTask({
      id: 'task-cloud-only',
      name: 'Cloud Only Whitespace',
      drive_id: 'drv-1',
      local_mount_root: '  ',
      folder_mappings: [
        {
          cloud_path: '/Anime',
          cloud_folder_id: 'f3',
          strm_sub_dir: 'anime',
          local_mount_path: '   ',
        },
      ],
    });

    const tasks = [pureLocalPerMapping, driveBackedPerMapping, cloudOnlyWhitespace];
    const { props } = renderTable({ tasks, filtered: tasks });

    const localMetricLabel = screen.getByText('挂载直扫任务');
    const localMetricCell = localMetricLabel.parentElement?.parentElement;
    expect(localMetricCell).not.toBeNull();
    expect(within(localMetricCell as HTMLElement).getByText('2')).toBeInTheDocument();
    expect(within(localMetricCell as HTMLElement).getByText('云盘任务 1')).toBeInTheDocument();

    const pureLocalRow = screen.getByText('Per-Mapping Local').closest('tr');
    expect(pureLocalRow).not.toBeNull();
    await user.click(within(pureLocalRow as HTMLElement).getByRole('button', { name: '扫本地' }));
    expect(props.onRunTask).toHaveBeenLastCalledWith(pureLocalPerMapping, 'full_local', false);

    await user.click(screen.getByRole('button', { name: '更多任务操作：Per-Mapping Local' }));
    expect(screen.queryByRole('menuitem', { name: '扫描本地挂载目录' })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: '增量同步（拉取最新变更）' })
    ).not.toBeInTheDocument();
    await user.click(await screen.findByRole('menuitem', { name: '演练：扫描本地目录' }));
    expect(props.onRunTask).toHaveBeenLastCalledWith(pureLocalPerMapping, 'full_local', true);

    const hybridRow = screen.getByText('Per-Mapping Hybrid').closest('tr');
    expect(hybridRow).not.toBeNull();
    expect(
      within(hybridRow as HTMLElement).getByRole('button', { name: '树同步' })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更多任务操作：Per-Mapping Hybrid' }));
    await user.click(await screen.findByRole('menuitem', { name: '扫描本地挂载目录' }));
    expect(props.onRunTask).toHaveBeenLastCalledWith(driveBackedPerMapping, 'full_local', false);

    await user.click(screen.getByRole('button', { name: '更多任务操作：Per-Mapping Hybrid' }));
    await user.click(await screen.findByRole('menuitem', { name: '演练：扫描本地目录' }));
    expect(props.onRunTask).toHaveBeenLastCalledWith(driveBackedPerMapping, 'full_local', true);

    await user.click(screen.getByRole('button', { name: '更多任务操作：Cloud Only Whitespace' }));
    expect(
      await screen.findByRole('menuitem', { name: '增量同步（拉取最新变更）' })
    ).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '扫描本地挂载目录' })).not.toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练：扫描本地目录' })).not.toBeInTheDocument();
  });

  it('announces filtered task counts and zero-match state via pre-mounted LiveStatus without moving focus', async () => {
    vi.useFakeTimers();
    try {
      const t1 = makeTask({ id: 't1', name: 'Movies Sync', enabled: true });
      const t2 = makeTask({ id: 't2', name: 'Shows Sync', enabled: false });
      const { container, rerenderWith } = renderTable({ tasks: [t1, t2], filtered: [t1, t2] });

      const liveRegion = screen.getByRole('status');
      expect(liveRegion).toHaveAttribute('aria-live', 'polite');
      expect(liveRegion).toHaveAttribute('aria-atomic', 'true');
      expect(liveRegion).toHaveTextContent('');

      const searchInput = screen.getByLabelText('搜索任务名或输出路径');
      searchInput.focus();
      expect(document.activeElement).toBe(searchInput);

      rerenderWith({ filtered: [t1], kw: 'Movies' });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('当前显示 1 个同步任务');
      expect(document.activeElement).toBe(searchInput);

      rerenderWith({ filtered: [], kw: 'Missing' });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('暂无匹配的同步任务');
      expect(document.activeElement).toBe(searchInput);

      vi.useRealTimers();
      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it('throws a descriptive error when useTasksListContext is called outside TasksListProvider', () => {
    function OrphanConsumer() {
      useTasksListContext();
      return null;
    }

    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      expect(() => render(<OrphanConsumer />)).toThrow(
        'useTasksListContext must be used within TasksListProvider'
      );
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it('renders mobile empty state and TaskMobileCard variants including switch toggle', async () => {
    const user = userEvent.setup();
    const originalMatchMedia = window.matchMedia;
    let toggledEnabled: boolean | null = null;
    installFetchRouter({
      'PUT /api/tasks/t-mob-1': ({ body }) => {
        toggledEnabled = (body as { enabled: boolean }).enabled;
        return { ...(body as object) };
      },
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
    });

    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: (query: string) => ({
        matches: query.includes('max-width'),
        media: query,
        onchange: null,
        addListener: () => {},
        removeListener: () => {},
        addEventListener: () => {},
        removeEventListener: () => {},
        dispatchEvent: () => false,
      }),
    });

    try {
      const pool = makePool({ id: 'pool-mob', name: 'Mobile Pool', account_ids: ['a1', 'a2'] });
      const drive = makeDrive({
        drive_id: 'drv-mob',
        drive_name: 'Mobile Drive',
        pool_id: 'pool-mob',
      });
      const accounts = [
        makeAccount({ id: 'a1', auth_type: 'service_account' }),
        makeAccount({ id: 'a2', auth_type: 'service_account' }),
      ];

      const busyTask = makeTask({
        id: 't-mob-1',
        name: 'Mobile Pool Task',
        enabled: true,
        drive_id: 'drv-mob',
        download_missing_meta: true,
        num_threads: 0,
        strm_output_dir: '/strm/mobile',
        folder_mappings: [
          {
            cloud_path: '/Movies',
            cloud_folder_id: 'f1',
            strm_sub_dir: 'mov',
            local_mount_path: '',
          },
          { cloud_path: '', cloud_folder_id: 'f2', strm_sub_dir: '', local_mount_path: '' },
          {
            cloud_path: '/Anime',
            cloud_folder_id: 'f3',
            strm_sub_dir: 'ani',
            local_mount_path: '',
          },
        ],
      });
      const manualDisabledTask = makeTask({
        id: 't-mob-2',
        name: 'Mobile Manual Task',
        enabled: false,
        drive_id: 'drv-single',
        download_missing_meta: true,
        num_threads: 4,
        strm_output_dir: '',
        folder_mappings: [],
        cloud_monitor_path: '',
      });
      const strmOnlyTask = makeTask({
        id: 't-mob-3',
        name: 'Mobile STRM Only',
        enabled: true,
        drive_id: 'drv-single',
        download_missing_meta: false,
        strm_output_dir: '/strm/only',
      });
      const localOnlyTask = makeTask({
        id: 't-mob-4',
        name: 'Mobile Local Only',
        enabled: true,
        drive_id: '',
        local_mount_root: '/mnt/local',
      });

      const { rerenderWith } = renderTable({
        tasks: [busyTask, manualDisabledTask, strmOnlyTask, localOnlyTask],
        filtered: [],
        drives: [
          drive,
          makeDrive({ drive_id: 'drv-single', drive_name: 'Single Drive', pool_id: '' }),
        ],
        pools: [pool],
        accounts,
      });

      expect(screen.getByText('暂无匹配的同步任务')).toBeInTheDocument();

      rerenderWith({
        filtered: [busyTask, manualDisabledTask, strmOnlyTask, localOnlyTask],
        runningTaskId: 't-mob-1',
        runningLabel: '按目录树同步',
      });

      const busyCard = screen.getByTestId('task-mobile-card-t-mob-1');
      expect(busyCard).toHaveClass('sf-row-selected');
      expect(within(busyCard).getByText('Mobile Pool (2)')).toBeInTheDocument();
      expect(within(busyCard).getByText(/自动 \d+ 流/)).toBeInTheDocument();
      expect(within(busyCard).getByText('另有 1 组目录映射')).toBeInTheDocument();
      expect(within(busyCard).getByText('→ /strm/mobile')).toBeInTheDocument();

      const manualCard = screen.getByTestId('task-mobile-card-t-mob-2');
      expect(within(manualCard).getByText('单主账号')).toBeInTheDocument();
      expect(within(manualCard).getByText('手动 4 流')).toBeInTheDocument();

      const strmOnlyCard = screen.getByTestId('task-mobile-card-t-mob-3');
      expect(within(strmOnlyCard).getByText('仅 STRM')).toBeInTheDocument();

      const localCard = screen.getByTestId('task-mobile-card-t-mob-4');
      expect(within(localCard).getByText('纯本地挂载目录')).toBeInTheDocument();

      await user.click(within(busyCard).getByRole('switch', { name: '启用任务 Mobile Pool Task' }));
      await waitFor(() => {
        expect(toggledEnabled).toBe(false);
      });
    } finally {
      Object.defineProperty(window, 'matchMedia', {
        configurable: true,
        writable: true,
        value: originalMatchMedia,
      });
    }
  });

  it('handles cancelled confirmations, cancelJob errors, cancelling state, manual concurrency, and no-target tasks', async () => {
    const user = userEvent.setup();
    let deleteCalled = false;
    let cancelAttempts = 0;

    installFetchRouter({
      'DELETE /api/tasks/t-edge-1': () => {
        deleteCalled = true;
        return { deleted: true };
      },
      'POST /api/jobs/job-fail-cancel/cancel': () => {
        cancelAttempts += 1;
        return jsonResponse({ error: '取消任务失败' }, 500);
      },
    });

    const manualTask = makeTask({
      id: 't-edge-1',
      name: 'Manual Conc Task',
      drive_id: 'drv-1',
      download_missing_meta: true,
      num_threads: 4,
      folder_mappings: [
        { cloud_path: '', cloud_folder_id: '', strm_sub_dir: '', local_mount_path: '' },
      ],
    });
    const cancellingTask = makeTask({
      id: 't-edge-2',
      name: 'Cancelling Task',
      drive_id: 'drv-1',
    });
    const noTargetTask = makeTask({
      id: 't-edge-3',
      name: 'No Target Task',
      drive_id: '',
      local_mount_root: '',
      folder_mappings: [
        { cloud_path: '/Empty', cloud_folder_id: '', strm_sub_dir: '', local_mount_path: '' },
      ],
    });

    const activeJobs: ActiveJob[] = [
      {
        id: 'job-fail-cancel',
        kind: 'task_sync',
        target_id: 't-edge-1',
        target_name: 'Manual Conc Task',
        action_label: '树同步',
        phase: '扫描中',
        processed: 10,
        started_at: '2026-12-22T09:00:00Z',
        can_cancel: true,
        state: 'running',
      },
      {
        id: 'job-cancelling',
        kind: 'task_sync',
        target_id: 't-edge-2',
        target_name: 'Cancelling Task',
        action_label: '树同步',
        phase: '收尾中',
        processed: 10,
        started_at: '2026-12-22T09:00:00Z',
        can_cancel: true,
        state: 'cancelling',
      },
    ];

    renderTable({
      tasks: [manualTask, cancellingTask, noTargetTask],
      filtered: [manualTask, cancellingTask, noTargetTask],
      activeJobs,
    });

    expect(screen.getByText('手动 4 流')).toBeInTheDocument();
    expect(screen.getByText('停止中')).toBeInTheDocument();

    // No-target task has neither 树同步 nor 扫本地 primary button.
    const noTargetRow = screen.getByText('No Target Task').closest('tr');
    expect(noTargetRow).not.toBeNull();
    expect(
      within(noTargetRow as HTMLElement).queryByRole('button', { name: '树同步' })
    ).not.toBeInTheDocument();
    expect(
      within(noTargetRow as HTMLElement).queryByRole('button', { name: '扫本地' })
    ).not.toBeInTheDocument();

    // Cancelling delete confirmation dialog aborts without calling DELETE.
    await user.click(screen.getByRole('button', { name: '更多任务操作：Manual Conc Task' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除任务' }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(deleteCalled).toBe(false);

    // Cancelling stop-job confirmation aborts without calling cancel API.
    const stopBtn = screen.getByRole('button', { name: /停止/ });
    await user.click(stopBtn);
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(cancelAttempts).toBe(0);

    // Confirming stop-job when API rejects reports an error toast.
    await user.click(stopBtn);
    await user.click(await screen.findByRole('button', { name: '确认停止' }));
    await waitFor(() => {
      expect(cancelAttempts).toBe(1);
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '取消任务失败' })
      );
    });
  });

  it('omits invalid last_run_at timestamps and exposes atomic live status while busy', () => {
    const taskWithBadDate = makeTask({
      id: 'task-bad-date',
      name: 'Bad Date Task',
      last_status: '最近同步成功',
      last_run_at: 'not-a-real-date',
    });
    const busyTask = makeTask({
      id: 'task-atomic-busy',
      name: 'Atomic Busy Task',
    });

    renderTable({
      tasks: [taskWithBadDate, busyTask],
      filtered: [taskWithBadDate, busyTask],
      runningTaskId: 'task-atomic-busy',
      runningLabel: '按目录树同步',
    });

    expect(screen.queryByText('Invalid Date')).not.toBeInTheDocument();
    const busyRow = screen.getByText('Atomic Busy Task').closest('tr');
    expect(busyRow).not.toBeNull();
    const statusRegion = within(busyRow as HTMLElement).getByRole('status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveAttribute('aria-atomic', 'true');
    expect(within(busyRow as HTMLElement).getByRole('button', { name: '树同步' })).toHaveAttribute(
      'aria-busy',
      'true'
    );
  });
});
