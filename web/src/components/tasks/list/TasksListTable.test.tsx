import { render, screen, waitFor, within } from '@testing-library/react';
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
import type { TasksListContextValue } from './tasksListContext';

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
      await vi.advanceTimersByTimeAsync(250);
      expect(liveRegion).toHaveTextContent('当前显示 1 个同步任务');
      expect(document.activeElement).toBe(searchInput);

      rerenderWith({ filtered: [], kw: 'Missing' });
      await vi.advanceTimersByTimeAsync(250);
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
});
