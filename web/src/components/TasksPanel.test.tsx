import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { TasksPanel } from './TasksPanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { installFetchRouter, makeAccount, makeConfig, makeDrive, makeTask } from '../test/fixtures';

describe('TasksPanel interactive flows', () => {
  it('populates creation defaults, validates required fields, updates folder mappings, and creates a task', async () => {
    const user = userEvent.setup();
    const cfg = makeConfig({
      strm_defaults: {
        default_strm_output_root: '/media/strm-default',
        default_strm_mode: 'cloud',
        default_cloud_link_type: 'cd2',
        default_cloud_base_url: 'http://127.0.0.1:19798',
        default_cloud_url_suffix: '',
        default_strm_exts: '.mkv;.mp4',
        default_meta_exts: '.nfo;.jpg',
        default_upload_whitelist: '.nfo',
        default_min_video_size_mb: 25,
        default_exclude_keywords: 'sample',
      },
    });

    const calls = installFetchRouter({
      'POST /api/tasks': (req) => ({ ...req.body, id: 'task-new' }),
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
    });

    setAppDomainsStateForTest({
      tasks: [],
      drives: [makeDrive()],
      pools: [],
      accounts: [makeAccount()],
      config: cfg,
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    // Open New Task modal
    await user.click(screen.getByRole('button', { name: /新建任务/ }));

    // Defaults populated from config.strm_defaults
    const nameInput = await screen.findByDisplayValue('新建同步任务');
    const outputInput = screen.getByDisplayValue('/media/strm-default');
    expect(nameInput).toBeInTheDocument();
    expect(outputInput).toBeInTheDocument();

    // Validation blocks saving when name is empty
    await user.clear(nameInput);
    await user.click(screen.getByRole('button', { name: '保存任务' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写任务名称与输出根目录' })
    );
    expect(calls).toHaveLength(0);

    // Fill task name, update first folder mapping row, and save
    await user.type(nameInput, 'Anime Library');
    const cloudPathInput = screen.getAllByPlaceholderText(/\/动漫\/2026新番/)[0];
    await user.clear(cloudPathInput);
    await user.type(cloudPathInput, '/Anime');

    await user.click(screen.getByRole('button', { name: '保存任务' }));

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'POST' && c.url === '/api/tasks')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(1);
    });
    const postCall = calls.find((c) => c.method === 'POST' && c.url === '/api/tasks')!;
    expect(postCall.body.name).toBe('Anime Library');
    expect(postCall.body.strm_output_dir).toBe('/media/strm-default');
    expect(postCall.body.folder_mappings[0].cloud_path).toBe('/Anime');
    expect(postCall.body.cloud_monitor_path).toBe('/Anime');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '同步任务已保存' })
    );
  });

  it('triggers live full_tree sync and dry-run sync with expected payloads and renders report', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-42', name: '4K Movies' });

    let seq = 0;
    const statsByJob = new Map<string, Record<string, unknown>>();
    const calls = installFetchRouter({
      'POST /api/tasks/task-42/run/start': (req) => {
        seq += 1;
        const jobId = `job-42-${seq}`;
        statsByJob.set(jobId, {
          task_id: 'task-42',
          task_name: '4K Movies',
          mode: req.body.mode,
          dry_run: req.body.dry_run,
          strm_created: 7,
          strm_updated: 1,
          strm_deleted: 0,
          folders_fast_deleted: 0,
          meta_downloaded: 3,
          meta_uploaded: 0,
          meta_deleted_or_gc: 0,
          empty_dirs_removed: 0,
          circuit_breaker_triggered: false,
          pending_approval_id: null,
          duration_ms: 145,
          sample_actions: [],
          errors: [],
        });
        return { started: true, job_id: jobId, message: '已启动后台同步' };
      },
      'GET /api/tasks/runs/job-42-1': () => ({
        job_id: 'job-42-1',
        task_id: 'task-42',
        task_name: '4K Movies',
        status: 'completed',
        stats: statsByJob.get('job-42-1') ?? null,
        error: null,
        finished_at: '2026-12-13T18:00:00Z',
      }),
      'GET /api/tasks/runs/job-42-2': () => ({
        job_id: 'job-42-2',
        task_id: 'task-42',
        task_name: '4K Movies',
        status: 'completed',
        stats: statsByJob.get('job-42-2') ?? null,
        error: null,
        finished_at: '2026-12-13T18:00:01Z',
      }),
      'GET /api/tasks': () => [task],
      'GET /api/overview': () => ({}),
    });

    setAppDomainsStateForTest({
      tasks: [task],
      drives: [makeDrive()],
      pools: [],
      accounts: [makeAccount()],
      config: makeConfig(),
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    // Live full_tree sync
    await user.click(screen.getByRole('button', { name: '树同步' }));
    expect(await screen.findByText('运行结果 - 4K Movies (full_tree)')).toBeInTheDocument();
    const startCalls = calls.filter((c) => c.url === '/api/tasks/task-42/run/start');
    expect(startCalls[0].body).toEqual({
      mode: 'full_tree',
      refresh_tree_first: false,
      dry_run: false,
      duplicate_policy: 'skip',
    });

    // Close report modal
    await user.keyboard('{Escape}');

    // Open RowActionMenu and trigger dry-run incremental sync
    await user.click(screen.getByRole('button', { name: '更多任务操作：4K Movies' }));
    await user.click(await screen.findByRole('menuitem', { name: '演练：增量同步（不落盘）' }));

    expect(await screen.findByText('运行结果 - 4K Movies (演练)')).toBeInTheDocument();
    const startCallsAfter = calls.filter((c) => c.url === '/api/tasks/task-42/run/start');
    expect(startCallsAfter[1].body).toEqual({
      mode: 'incremental_api',
      refresh_tree_first: false,
      dry_run: true,
      duplicate_policy: 'skip',
    });
    expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(2);
  });

  it('renders nothing when app config is not yet loaded', () => {
    setAppDomainsStateForTest({
      tasks: [],
      drives: [],
      pools: [],
      accounts: [],
      config: null,
    });

    const { container } = render(
      <ConfirmProvider>
        <TasksPanel
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    expect(container.firstChild).toBeNull();
  });

  it('triggers sync-all-incremental and surfaces success and error toasts', async () => {
    const user = userEvent.setup();
    let shouldFail = false;

    const calls = installFetchRouter({
      'POST /api/actions/sync-all-incremental': () => {
        if (shouldFail) {
          throw new Error('批量增量同步失败');
        }
        return { triggered_drives: 2, message: '已触发 2 个网盘的增量同步' };
      },
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
    });

    setAppDomainsStateForTest({
      tasks: [],
      drives: [makeDrive()],
      pools: [],
      accounts: [makeAccount()],
      config: makeConfig(),
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    const syncAllButton = screen.getByRole('button', { name: /全盘增量同步/ });
    await user.click(syncAllButton);

    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'POST' && c.url === '/api/actions/sync-all-incremental')
      ).toBe(true);
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已触发 2 个网盘的增量同步' })
      );
    });

    shouldFail = true;
    await user.click(syncAllButton);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '批量增量同步失败' })
      );
    });
  });

  it('opens and closes directory picker modal while editing an existing task', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Main Media Drive' });
    const task = makeTask({ id: 'task-edit-1', name: 'Existing Task', drive_id: 'drv-1' });

    installFetchRouter({
      'GET /api/drives/drv-1/tree/browse': () => ({
        drive_id: 'drv-1',
        parent_id: 'root',
        path: '/',
        items: [],
      }),
    });

    setAppDomainsStateForTest({
      tasks: [task],
      drives: [drive],
      pools: [],
      accounts: [makeAccount()],
      config: makeConfig(),
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '更多任务操作：Existing Task' }));
    await user.click(await screen.findByRole('menuitem', { name: '编辑任务配置' }));

    expect(await screen.findByDisplayValue('Existing Task')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /从网盘目录树勾选文件夹/ }));
    expect(await screen.findByText('选择网盘监控文件夹 (支持多选)')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await user.keyboard('{Escape}');
  });
});
