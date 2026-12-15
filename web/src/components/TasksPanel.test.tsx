import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { TasksPanel } from './TasksPanel';
import { ConfirmProvider } from './UiPrimitives';
import { installFetchRouter, makeAccount, makeConfig, makeDrive, makeTask } from '../test/fixtures';

describe('TasksPanel interactive flows', () => {
  it('populates creation defaults, validates required fields, updates folder mappings, and creates a task', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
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
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          tasks={[]}
          drives={[makeDrive()]}
          pools={[]}
          accounts={[makeAccount()]}
          config={cfg}
          activeJobs={[]}
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRefreshAll={onRefreshAll}
          onTriggerJobPoll={vi.fn()}
          notify={notify}
        />
      </ConfirmProvider>
    );

    // Open New Task modal
    await user.click(screen.getByRole('button', { name: /新建任务/ }));

    // Defaults populated from config.strm_defaults
    const nameInput = screen.getByDisplayValue('新建同步任务');
    const outputInput = screen.getByDisplayValue('/media/strm-default');
    expect(nameInput).toBeInTheDocument();
    expect(outputInput).toBeInTheDocument();

    // Validation blocks saving when name is empty
    await user.clear(nameInput);
    await user.click(screen.getByRole('button', { name: '保存任务' }));
    expect(notify).toHaveBeenCalledWith('error', '请填写任务名称与输出根目录');
    expect(calls).toHaveLength(0);

    // Fill task name, update first folder mapping row, and save
    await user.type(nameInput, 'Anime Library');
    const cloudPathInput = screen.getAllByPlaceholderText(/\/动漫\/2026新番/)[0];
    await user.clear(cloudPathInput);
    await user.type(cloudPathInput, '/Anime');

    await user.click(screen.getByRole('button', { name: '保存任务' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].method).toBe('POST');
    expect(calls[0].url).toBe('/api/tasks');
    expect(calls[0].body.name).toBe('Anime Library');
    expect(calls[0].body.strm_output_dir).toBe('/media/strm-default');
    expect(calls[0].body.folder_mappings[0].cloud_path).toBe('/Anime');
    expect(calls[0].body.cloud_monitor_path).toBe('/Anime');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledWith('success', '同步任务已保存');
  });

  it('triggers live full_tree sync and dry-run sync with expected payloads and renders report', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const onTriggerJobPoll = vi.fn();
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
    });

    render(
      <ConfirmProvider>
        <TasksPanel
          tasks={[task]}
          drives={[makeDrive()]}
          pools={[]}
          accounts={[makeAccount()]}
          config={makeConfig()}
          activeJobs={[]}
          presetDraft={null}
          onClearPresetDraft={vi.fn()}
          onOpenDriveDuplicates={vi.fn()}
          onRefreshAll={onRefreshAll}
          onTriggerJobPoll={onTriggerJobPoll}
          notify={notify}
        />
      </ConfirmProvider>
    );

    // Live full_tree sync
    await user.click(screen.getByRole('button', { name: '更多任务操作：4K Movies' }));
    await user.click(await screen.findByRole('menuitem', { name: '树同步（全量目录树）' }));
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
    expect(onRefreshAll).toHaveBeenCalledTimes(2);
  });
});
