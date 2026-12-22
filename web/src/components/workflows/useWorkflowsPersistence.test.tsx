import React from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { resetActiveJobsStore } from '../../stores/activeJobsStore';
import { installFetchRouter, jsonResponse, makeWorkflow } from '../../test/fixtures';
import type { WorkflowDefinition, WorkflowRunRecord } from '../../types';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useWorkflowsPersistence } from './useWorkflowsPersistence';

function makeRun(overrides: Partial<WorkflowRunRecord> = {}): WorkflowRunRecord {
  return {
    id: 'run-1',
    workflow_id: 'wf-1',
    workflow_name: 'Nightly Pipeline',
    trigger_source: 'manual',
    status: 'success',
    started_at: '2026-01-01T03:00:00Z',
    duration_ms: 2000,
    summary: 'All 2 nodes succeeded',
    node_runs: [
      {
        node_id: 'n1',
        kind: 'trigger_cron',
        label: '每晚定时',
        status: 'success',
        duration_ms: 5,
        summary: 'Triggered',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
      {
        node_id: 'n2',
        kind: 'task_sync',
        label: '同步电影',
        status: 'success',
        duration_ms: 1995,
        summary: 'Synced 12 files',
        strm_created: 12,
        strm_deleted: 0,
        changed_count: 12,
      },
    ],
    ...overrides,
  };
}

function wrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useWorkflowsPersistence', () => {
  it('loads workflows and runs on mount and computes activeRun and nodeRunMap', async () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'Pipeline A' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Pipeline B' });
    const run1 = makeRun({ id: 'run-1', workflow_id: 'wf-1' });
    const notify = vi.fn();

    installFetchRouter({
      'GET /api/workflows': () => [wf1, wf2],
      'GET /api/workflows/wf-1/runs': () => [run1],
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.workflows).toHaveLength(2);
      expect(result.current.activeId).toBe('wf-1');
      expect(result.current.draft?.id).toBe('wf-1');
      expect(result.current.runs).toHaveLength(1);
    });

    expect(result.current.dirty).toBe(false);
    expect(result.current.activeRun?.id).toBe('run-1');
    expect(result.current.nodeRunMap.n1?.status).toBe('success');
    expect(result.current.nodeRunMap.n2?.summary).toBe('Synced 12 files');
    expect(notify).not.toHaveBeenCalled();
  });

  it('handles empty workflow list and API errors during initial load', async () => {
    const notify = vi.fn();
    installFetchRouter({
      'GET /api/workflows': () => [],
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.workflows).toEqual([]);
    });
    expect(result.current.activeId).toBe('');
    expect(result.current.draft).toBeNull();
    expect(result.current.runs).toEqual([]);

    // Now simulate server error on load
    const errNotify = vi.fn();
    installFetchRouter({
      'GET /api/workflows': () => jsonResponse({ error: 'database unavailable' }, 500),
    });

    renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: errNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(errNotify).toHaveBeenCalledWith(
        'error',
        expect.stringContaining('database unavailable')
      );
    });
  });

  it('guards workflow switching when dirty via confirm dialog and resets selection on switch', async () => {
    const user = userEvent.setup();
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'WF One' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'WF Two' });
    const onResetSelection = vi.fn();

    installFetchRouter({
      'GET /api/workflows': () => [wf1, wf2],
      'GET /api/workflows/wf-1/runs': () => [],
      'GET /api/workflows/wf-2/runs': () => [makeRun({ id: 'run-2', workflow_id: 'wf-2' })],
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: vi.fn(),
          onResetSelection,
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    // Make draft dirty
    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, name: 'Modified WF One' }));
    });
    expect(result.current.dirty).toBe(true);

    // Attempt to switch -> cancel confirmation
    let switchPromise: Promise<void>;
    act(() => {
      switchPromise = result.current.selectWorkflow(wf2);
    });
    const cancelBtn = await screen.findByRole('button', { name: '取消' });
    await user.click(cancelBtn);
    await act(async () => {
      await switchPromise!;
    });

    expect(result.current.activeId).toBe('wf-1');
    expect(result.current.draft?.name).toBe('Modified WF One');
    expect(onResetSelection).not.toHaveBeenCalled();

    // Attempt to switch again -> confirm
    act(() => {
      switchPromise = result.current.selectWorkflow(wf2);
    });
    const confirmBtn = await screen.findByRole('button', { name: '放弃修改并切换' });
    await user.click(confirmBtn);
    await act(async () => {
      await switchPromise!;
    });

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-2');
      expect(result.current.runs).toHaveLength(1);
    });
    expect(result.current.dirty).toBe(false);
    expect(onResetSelection).toHaveBeenCalledTimes(1);
  });

  it('creates workflow, reveals one-time webhook token, saves draft, and handles save errors', async () => {
    const notify = vi.fn();
    const onWorkflowCreated = vi.fn();
    let stored: WorkflowDefinition[] = [makeWorkflow({ id: 'wf-1', name: 'Initial WF' })];

    const calls = installFetchRouter({
      'GET /api/workflows': () => stored,
      'GET /api/workflows/wf-1/runs': () => [],
      'GET /api/workflows/wf-new/runs': () => [],
      'POST /api/workflows': (req) => {
        const created = makeWorkflow({
          ...req.body,
          id: 'wf-new',
          webhook_token: 'one-time-tok-123',
        });
        stored = [...stored, created];
        return created;
      },
      'PUT /api/workflows/wf-new': (req) => {
        if (req.body.name === 'FAIL_SAVE') {
          return jsonResponse({ error: 'save rejected' }, 400);
        }
        stored = stored.map((w) => (w.id === 'wf-new' ? req.body : w));
        return req.body;
      },
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated,
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    await act(async () => {
      await result.current.createNewWorkflow({ name: 'Created WF' });
    });

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-new');
    });
    expect(onWorkflowCreated).toHaveBeenCalledTimes(1);
    expect(result.current.revealedTokens['wf-new']).toBe('one-time-tok-123');
    expect(notify).toHaveBeenCalledWith(
      'success',
      expect.stringContaining('Webhook 密钥仅展示一次')
    );

    // Edit & save successfully
    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, name: 'Saved WF' }));
    });
    expect(result.current.dirty).toBe(true);

    let saveOk = false;
    await act(async () => {
      saveOk = await result.current.saveDraft();
    });
    expect(saveOk).toBe(true);
    expect(result.current.dirty).toBe(false);
    expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/workflows/wf-new')).toBe(true);
    expect(notify).toHaveBeenCalledWith('success', '工作流已保存');

    // Edit & fail save -> dirty stays true, returns false, and error is notified
    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, name: 'FAIL_SAVE' }));
    });
    await act(async () => {
      saveOk = await result.current.saveDraft();
    });
    expect(saveOk).toBe(false);
    expect(result.current.dirty).toBe(true);
    expect(notify).toHaveBeenCalledWith('error', expect.stringContaining('save rejected'));
  });

  it('guards createNewWorkflow when dirty and resets selection on confirmation', async () => {
    const user = userEvent.setup();
    const onResetSelection = vi.fn();
    const onWorkflowCreated = vi.fn();
    let stored: WorkflowDefinition[] = [makeWorkflow({ id: 'wf-1', name: 'Dirty WF' })];

    const calls = installFetchRouter({
      'GET /api/workflows': () => stored,
      'GET /api/workflows/wf-1/runs': () => [],
      'GET /api/workflows/wf-created/runs': () => [],
      'POST /api/workflows': (req) => {
        const created = makeWorkflow({
          ...req.body,
          id: 'wf-created',
        });
        stored = [...stored, created];
        return created;
      },
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: vi.fn(),
          onResetSelection,
          onWorkflowCreated,
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, name: 'Unsaved Edit' }));
    });
    expect(result.current.dirty).toBe(true);

    // Cancel confirmation -> zero POST calls and draft stays intact
    let createPromise: Promise<void>;
    act(() => {
      createPromise = result.current.createNewWorkflow({ name: 'Should Not Create' });
    });
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await act(async () => {
      await createPromise!;
    });

    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/workflows')).toHaveLength(0);
    expect(result.current.draft?.name).toBe('Unsaved Edit');
    expect(onResetSelection).not.toHaveBeenCalled();

    // Confirm creation -> creates workflow, resets selection, and loads new draft
    act(() => {
      createPromise = result.current.createNewWorkflow({ name: 'Fresh WF' });
    });
    await user.click(await screen.findByRole('button', { name: '放弃修改并新建' }));
    await act(async () => {
      await createPromise!;
    });

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-created');
    });
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/workflows')).toHaveLength(1);
    expect(onWorkflowCreated).toHaveBeenCalledTimes(1);
    expect(onResetSelection).toHaveBeenCalledTimes(1);
    expect(result.current.dirty).toBe(false);
  });

  it('aborts runCurrentWorkflow when auto-save fails with HTTP 400 or 500', async () => {
    const notify = vi.fn();
    const onShowRuns = vi.fn();
    let failStatus = 400;
    const stored: WorkflowDefinition[] = [makeWorkflow({ id: 'wf-1', name: 'Guarded Run WF' })];

    const calls = installFetchRouter({
      'GET /api/workflows': () => stored,
      'GET /api/workflows/wf-1/runs': () => [],
      'PUT /api/workflows/wf-1': () =>
        jsonResponse({ error: `save failed ${failStatus}` }, failStatus),
      'POST /api/workflows/wf-1/run': () => makeRun({ id: 'should-not-run' }),
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, name: 'Invalid Edit' }));
    });
    expect(result.current.dirty).toBe(true);

    // HTTP 400 save failure aborts run
    await act(async () => {
      await result.current.runCurrentWorkflow();
    });
    expect(calls.some((c) => c.method === 'POST' && c.url === '/api/workflows/wf-1/run')).toBe(
      false
    );
    expect(result.current.dirty).toBe(true);
    expect(onShowRuns).not.toHaveBeenCalled();
    expect(notify).toHaveBeenCalledWith('error', expect.stringContaining('save failed 400'));

    // HTTP 500 save failure also aborts run
    failStatus = 500;
    await act(async () => {
      await result.current.runCurrentWorkflow();
    });
    expect(calls.some((c) => c.method === 'POST' && c.url === '/api/workflows/wf-1/run')).toBe(
      false
    );
    expect(result.current.dirty).toBe(true);
    expect(notify).toHaveBeenCalledWith('error', expect.stringContaining('save failed 500'));
  });

  it('auto-saves dirty draft before running, polls jobs, shows runs, rotates token, and deletes workflow', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onTriggerJobPoll = vi.fn();
    const onShowRuns = vi.fn();
    let stored: WorkflowDefinition[] = [makeWorkflow({ id: 'wf-1', name: 'Runnable WF' })];
    let runRecords: WorkflowRunRecord[] = [];

    const calls = installFetchRouter({
      'GET /api/workflows': () => stored,
      'GET /api/workflows/wf-1/runs': () => runRecords,
      'PUT /api/workflows/wf-1': (req) => {
        stored = [req.body];
        return req.body;
      },
      'POST /api/workflows/wf-1/run': () => {
        const rec = makeRun({ id: 'run-99', status: 'success', summary: 'Completed cleanly' });
        runRecords = [rec];
        return rec;
      },
      'POST /api/workflows/wf-1/rotate-token': () => ({
        ...stored[0],
        webhook_token: 'rotated-tok-789',
      }),
      'DELETE /api/workflows/wf-1': () => {
        stored = [];
        return { ok: true };
      },
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll,
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    // Make dirty and run -> should auto-save before running
    act(() => {
      result.current.commitHistory((prev) => ({ ...prev, description: 'Updated before run' }));
    });
    await act(async () => {
      await result.current.runCurrentWorkflow();
    });

    expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/workflows/wf-1')).toBe(true);
    expect(calls.some((c) => c.method === 'POST' && c.url === '/api/workflows/wf-1/run')).toBe(
      true
    );
    expect(result.current.dirty).toBe(false);
    expect(result.current.activeRun?.id).toBe('run-99');
    expect(onShowRuns).toHaveBeenCalledTimes(1);
    expect(onTriggerJobPoll).toHaveBeenCalled();
    expect(notify).toHaveBeenCalledWith(
      'success',
      '工作流「Runnable WF」运行完成：Completed cleanly'
    );

    // Rotate webhook token with confirmation
    let rotatePromise: Promise<void>;
    act(() => {
      rotatePromise = result.current.rotateWebhookToken();
    });
    await user.click(await screen.findByRole('button', { name: '确认重置' }));
    await act(async () => {
      await rotatePromise!;
    });

    expect(result.current.revealedTokens['wf-1']).toBe('rotated-tok-789');
    expect(notify).toHaveBeenCalledWith(
      'success',
      '已重置 Webhook 密钥，新密钥仅展示一次，请立即复制保存'
    );

    // Delete workflow with confirmation
    let deletePromise: Promise<void>;
    act(() => {
      deletePromise = result.current.deleteCurrentWorkflow();
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise!;
    });

    await waitFor(() => {
      expect(result.current.workflows).toEqual([]);
      expect(result.current.draft).toBeNull();
    });
    expect(notify).toHaveBeenCalledWith('info', '已删除工作流');
  });

  it('catches deleteCurrentWorkflow errors and reports an error toast', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const wf = makeWorkflow({ id: 'wf-err', name: 'Locked WF' });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-err/runs': () => [],
      'DELETE /api/workflows/wf-err': () =>
        jsonResponse({ error: '工作流正在运行，无法删除' }, 409),
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-err');
    });

    let deletePromise: Promise<void>;
    act(() => {
      deletePromise = result.current.deleteCurrentWorkflow();
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise!;
    });

    expect(notify).toHaveBeenCalledWith('error', '工作流正在运行，无法删除');
  });

  it('tracks loadingWorkflows and loadingRuns and ignores stale aborted requests', async () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'Flow One' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Flow Two' });
    let resolveWorkflows!: (value: WorkflowDefinition[]) => void;
    let resolveRuns1!: (value: WorkflowRunRecord[]) => void;
    let resolveRuns2!: (value: WorkflowRunRecord[]) => void;

    installFetchRouter({
      'GET /api/workflows': () =>
        new Promise<WorkflowDefinition[]>((resolve) => {
          resolveWorkflows = resolve;
        }),
      'GET /api/workflows/wf-1/runs': () =>
        new Promise<WorkflowRunRecord[]>((resolve) => {
          resolveRuns1 = resolve;
        }),
      'GET /api/workflows/wf-2/runs': () =>
        new Promise<WorkflowRunRecord[]>((resolve) => {
          resolveRuns2 = resolve;
        }),
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: vi.fn(),
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    expect(result.current.loadingWorkflows).toBe(true);

    resolveWorkflows([wf1, wf2]);
    await waitFor(() => {
      expect(result.current.loadingWorkflows).toBe(false);
      expect(result.current.loadingRuns).toBe(true);
    });

    await act(async () => {
      await result.current.selectWorkflow(wf2);
    });
    expect(result.current.loadingRuns).toBe(true);

    resolveRuns1([makeRun({ id: 'stale-run', workflow_id: 'wf-1' })]);
    await Promise.resolve();
    expect(result.current.loadingRuns).toBe(true);
    expect(result.current.runs).toEqual([]);

    resolveRuns2([makeRun({ id: 'fresh-run', workflow_id: 'wf-2' })]);
    await waitFor(() => {
      expect(result.current.loadingRuns).toBe(false);
      expect(result.current.runs).toHaveLength(1);
    });
    expect(result.current.runs[0].id).toBe('fresh-run');
  });

  it('clears the 1200ms background refresh timer on workflow switch and unmount', async () => {
    vi.useFakeTimers();
    try {
      const wf1 = makeWorkflow({ id: 'wf-1', name: 'Background Flow A' });
      const wf2 = makeWorkflow({ id: 'wf-2', name: 'Background Flow B' });

      const calls = installFetchRouter({
        'GET /api/workflows': () => [wf1, wf2],
        'GET /api/workflows/wf-1/runs': () => [],
        'GET /api/workflows/wf-2/runs': () => [makeRun({ id: 'run-b', workflow_id: 'wf-2' })],
        'POST /api/workflows/wf-1/run': () =>
          makeRun({ id: 'run-bg-1', workflow_id: 'wf-1', status: 'running' }),
        'POST /api/workflows/wf-2/run': () =>
          makeRun({ id: 'run-bg-2', workflow_id: 'wf-2', status: 'running' }),
      });

      const { result, unmount } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll: vi.fn(),
            notify: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns: vi.fn(),
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(result.current.activeId).toBe('wf-1');

      const wf1RunsBefore = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs'
      ).length;

      // Start wf-1 in background (schedules 1200ms timer), then switch to wf-2 before it fires
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      await act(async () => {
        await result.current.selectWorkflow(wf2);
      });

      await act(async () => {
        vi.advanceTimersByTime(1500);
        await Promise.resolve();
      });

      // The cancelled wf-1 timer must not fire another GET /api/workflows/wf-1/runs
      const wf1RunsAfterSwitch = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs'
      ).length;
      expect(wf1RunsAfterSwitch).toBe(wf1RunsBefore);
      expect(result.current.activeId).toBe('wf-2');
      expect(result.current.runs[0]?.id).toBe('run-b');

      // Start wf-2 in background, then unmount before the 1200ms timer fires
      const wf2RunsBefore = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-2/runs'
      ).length;
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      unmount();

      await act(async () => {
        vi.advanceTimersByTime(1500);
        await Promise.resolve();
      });

      const wf2RunsAfterUnmount = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-2/runs'
      ).length;
      expect(wf2RunsAfterUnmount).toBe(wf2RunsBefore);
    } finally {
      vi.useRealTimers();
    }
  });

  it('ignores stale runWorkflow and loadRuns completions after switching to another workflow', async () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'Slow Run Flow' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Active Flow' });
    const onShowRuns = vi.fn();
    let resolveRunWf1!: (value: WorkflowRunRecord) => void;
    let resolveManualStaleLoad!: (value: WorkflowRunRecord[]) => void;
    let wf1RunsCallCount = 0;

    installFetchRouter({
      'GET /api/workflows': () => [wf1, wf2],
      'GET /api/workflows/wf-1/runs': () => {
        wf1RunsCallCount += 1;
        if (wf1RunsCallCount === 1) return [];
        return new Promise<WorkflowRunRecord[]>((resolve) => {
          resolveManualStaleLoad = resolve;
        });
      },
      'GET /api/workflows/wf-2/runs': () => [makeRun({ id: 'run-wf2', workflow_id: 'wf-2' })],
      'POST /api/workflows/wf-1/run': () =>
        new Promise<WorkflowRunRecord>((resolve) => {
          resolveRunWf1 = resolve;
        }),
    });

    const { result } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: vi.fn(),
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-1');
    });

    // Start wf-1 run and switch to wf-2 while POST /run is still in flight
    let runPromise!: Promise<void>;
    act(() => {
      runPromise = result.current.runCurrentWorkflow();
    });

    await act(async () => {
      await result.current.selectWorkflow(wf2);
    });
    await waitFor(() => {
      expect(result.current.activeId).toBe('wf-2');
      expect(result.current.activeRun?.id).toBe('run-wf2');
    });

    // Resolve wf-1 run after user switched to wf-2 -> must not overwrite wf-2 runs or open runs panel
    await act(async () => {
      resolveRunWf1(makeRun({ id: 'stale-run-wf1', workflow_id: 'wf-1', status: 'success' }));
      await runPromise;
    });
    expect(result.current.activeId).toBe('wf-2');
    expect(result.current.activeRun?.id).toBe('run-wf2');
    expect(onShowRuns).not.toHaveBeenCalled();

    // Direct stale loadRuns('wf-1') completion while wf-2 is active is also ignored
    let staleLoadPromise!: Promise<void>;
    act(() => {
      staleLoadPromise = result.current.loadRuns('wf-1');
    });
    await act(async () => {
      resolveManualStaleLoad([makeRun({ id: 'stale-load-wf1', workflow_id: 'wf-1' })]);
      await staleLoadPromise;
    });
    expect(result.current.activeRun?.id).toBe('run-wf2');
    expect(result.current.runs.map((r) => r.id)).toEqual(['run-wf2']);
  });

  it('polls async runs across multiple backoff attempts until the returned run ID appears', async () => {
    vi.useFakeTimers();
    try {
      const notify = vi.fn();
      const onShowRuns = vi.fn();
      const onTriggerJobPoll = vi.fn();
      let wf = makeWorkflow({ id: 'wf-1', name: 'Async Poll Flow', last_status: '' });
      let runListCalls = 0;

      const calls = installFetchRouter({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-1/runs': () => {
          runListCalls += 1;
          if (runListCalls === 1) return [];
          if (runListCalls === 2) return [];
          if (runListCalls === 3) {
            return [makeRun({ id: 'run-older', workflow_id: 'wf-1', status: 'success' })];
          }
          wf = { ...wf, last_status: 'success: 成功 2 / 失败 0 / 跳过 0（3400ms）' };
          return [
            makeRun({
              id: 'run-async-42',
              workflow_id: 'wf-1',
              status: 'success',
              summary: '成功 2 / 失败 0 / 跳过 0（3400ms）',
            }),
            makeRun({ id: 'run-older', workflow_id: 'wf-1', status: 'success' }),
          ];
        },
        'POST /api/workflows/wf-1/run': () =>
          makeRun({
            id: 'run-async-42',
            workflow_id: 'wf-1',
            status: 'running',
            summary: '启动中',
          }),
      });

      const { result } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll,
            notify,
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns,
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(result.current.activeId).toBe('wf-1');

      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      expect(onShowRuns).not.toHaveBeenCalled();

      // First poll at 1000ms: run not persisted yet.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(result.current.activeRun).toBeNull();
      expect(onShowRuns).not.toHaveBeenCalled();

      // Second poll at +1500ms: only older run present.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1500);
      });
      expect(onShowRuns).not.toHaveBeenCalled();

      // Third poll at +2000ms: matching run ID appears.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(result.current.activeRun?.id).toBe('run-async-42');
      expect(result.current.runs.map((r) => r.id)).toEqual(['run-async-42', 'run-older']);
      expect(result.current.workflows[0]?.last_status).toContain('成功 2');
      expect(onShowRuns).toHaveBeenCalledTimes(1);
      expect(notify).toHaveBeenCalledWith(
        'success',
        '工作流「Async Poll Flow」运行完成：成功 2 / 失败 0 / 跳过 0（3400ms）'
      );

      // No further polls after the matching run is found.
      const runPollCountAfterFound = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs'
      ).length;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20000);
      });
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs')
      ).toHaveLength(runPollCountAfterFound);
    } finally {
      vi.useRealTimers();
    }
  });

  it('aborts in-flight async poll on workflow switch and unmount without overwriting active runs', async () => {
    vi.useFakeTimers();
    try {
      const wf1 = makeWorkflow({ id: 'wf-1', name: 'Flow One' });
      const wf2 = makeWorkflow({ id: 'wf-2', name: 'Flow Two' });
      const onShowRuns = vi.fn();
      let wf1RunsCount = 0;
      let resolveInFlightPoll!: (value: WorkflowRunRecord[]) => void;

      const calls = installFetchRouter({
        'GET /api/workflows': () => [wf1, wf2],
        'GET /api/workflows/wf-1/runs': () => {
          wf1RunsCount += 1;
          if (wf1RunsCount === 1) return [];
          return new Promise<WorkflowRunRecord[]>((resolve) => {
            resolveInFlightPoll = resolve;
          });
        },
        'GET /api/workflows/wf-2/runs': () => [makeRun({ id: 'run-wf2', workflow_id: 'wf-2' })],
        'POST /api/workflows/wf-1/run': () =>
          makeRun({ id: 'run-bg-1', workflow_id: 'wf-1', status: 'running' }),
        'POST /api/workflows/wf-2/run': () =>
          makeRun({ id: 'run-bg-2', workflow_id: 'wf-2', status: 'running' }),
      });

      const { result, unmount } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll: vi.fn(),
            notify: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns,
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      await act(async () => {
        await result.current.runCurrentWorkflow();
      });

      // Trigger the first poll so a GET /api/workflows/wf-1/runs request is in flight.
      await act(async () => {
        vi.advanceTimersByTime(1000);
        await Promise.resolve();
      });
      expect(wf1RunsCount).toBe(2);

      // Capture the AbortSignal passed to the in-flight poll request.
      const fetchCalls = vi.mocked(globalThis.fetch).mock.calls;
      const inFlightInit = fetchCalls[fetchCalls.length - 1]?.[1] as RequestInit | undefined;
      expect(inFlightInit?.signal).toBeDefined();
      expect(inFlightInit?.signal?.aborted).toBe(false);

      // Switch to wf-2 while wf-1's poll is in flight.
      await act(async () => {
        await result.current.selectWorkflow(wf2);
      });
      expect(inFlightInit?.signal?.aborted).toBe(true);
      expect(result.current.activeId).toBe('wf-2');
      expect(result.current.activeRun?.id).toBe('run-wf2');

      // Even if the stale poll promise later resolves, wf-2's runs must not be overwritten.
      await act(async () => {
        resolveInFlightPoll([makeRun({ id: 'run-bg-1', workflow_id: 'wf-1', status: 'success' })]);
        await Promise.resolve();
      });
      expect(result.current.activeRun?.id).toBe('run-wf2');
      expect(onShowRuns).not.toHaveBeenCalled();

      // Trigger async run on wf-2 and unmount before poll fires; no further polls should happen.
      const wf2RunsBefore = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-2/runs'
      ).length;
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      unmount();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(15000);
      });
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/workflows/wf-2/runs')
      ).toHaveLength(wf2RunsBefore);
    } finally {
      vi.useRealTimers();
    }
  });

  it('stops async run polling cleanly once the bounded backoff budget expires', async () => {
    vi.useFakeTimers();
    try {
      const wf = makeWorkflow({ id: 'wf-1', name: 'Long Running Flow' });
      const calls = installFetchRouter({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-1/runs': () => [],
        'POST /api/workflows/wf-1/run': () =>
          makeRun({ id: 'run-never-finishes', workflow_id: 'wf-1', status: 'running' }),
      });

      const { result } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll: vi.fn(),
            notify: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns: vi.fn(),
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      const initialRunCalls = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs'
      ).length;

      await act(async () => {
        await result.current.runCurrentWorkflow();
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(120000);
      });

      const totalPollCalls =
        calls.filter((c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs').length -
        initialRunCalls;
      expect(totalPollCalls).toBe(12);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(60000);
      });
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs').length -
          initialRunCalls
      ).toBe(12);
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps active async run polling alive when a duplicate run trigger is rejected with HTTP 409', async () => {
    vi.useFakeTimers();
    try {
      const notify = vi.fn();
      const onShowRuns = vi.fn();
      const onTriggerJobPoll = vi.fn();
      let wf = makeWorkflow({ id: 'wf-1', name: 'Conflict Poll Flow', last_status: '' });
      let runPostCalls = 0;
      let runListCalls = 0;

      installFetchRouter({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-1/runs': () => {
          runListCalls += 1;
          if (runListCalls <= 2) return [];
          wf = { ...wf, last_status: 'success: 完成 2 个节点' };
          return [
            makeRun({
              id: 'run-first',
              workflow_id: 'wf-1',
              status: 'success',
              summary: '完成 2 个节点',
            }),
          ];
        },
        'POST /api/workflows/wf-1/run': () => {
          runPostCalls += 1;
          if (runPostCalls === 1) {
            return makeRun({
              id: 'run-first',
              workflow_id: 'wf-1',
              status: 'running',
              summary: '启动中',
            });
          }
          return jsonResponse({ error: '工作流已在运行中' }, 409);
        },
      });

      const { result } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll,
            notify,
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns,
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(result.current.activeId).toBe('wf-1');

      // Start the first async run.
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      expect(result.current.running).toBe(false);

      // First poll at 1000ms: run is still executing.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(result.current.activeRun).toBeNull();
      expect(onShowRuns).not.toHaveBeenCalled();

      // Duplicate manual run click returns HTTP 409 and must not cancel polling for run-first.
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      expect(notify).toHaveBeenCalledWith('error', '工作流已在运行中');

      // Second poll at +1500ms still fires and completes run-first.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1500);
      });
      expect(result.current.activeRun?.id).toBe('run-first');
      expect(result.current.workflows[0]?.last_status).toBe('success: 完成 2 个节点');
      expect(onShowRuns).toHaveBeenCalledTimes(1);
      expect(notify).toHaveBeenCalledWith(
        'success',
        '工作流「Conflict Poll Flow」运行完成：完成 2 个节点'
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it('suppresses stale callbacks across create, save, rotate, and delete when unmounted or session resets mid-flight', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-guard', name: 'Guarded WF' });

    let resolveCreate!: (value: WorkflowDefinition) => void;
    let resolveSave!: (value: Response) => void;
    let resolveRotate!: (value: WorkflowDefinition) => void;
    let resolveDelete!: (value: Response) => void;

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-guard/runs': () => [],
      'POST /api/workflows': () =>
        new Promise<WorkflowDefinition>((resolve) => {
          resolveCreate = resolve;
        }),
      'PUT /api/workflows/wf-guard': () =>
        new Promise<Response>((resolve) => {
          resolveSave = resolve;
        }),
      'POST /api/workflows/wf-guard/rotate-token': () =>
        new Promise<WorkflowDefinition>((resolve) => {
          resolveRotate = resolve;
        }),
      'DELETE /api/workflows/wf-guard': () =>
        new Promise<Response>((resolve) => {
          resolveDelete = resolve;
        }),
    });

    // createNewWorkflow: unmount mid-flight suppresses notify & onWorkflowCreated
    const createNotify = vi.fn();
    const onWorkflowCreated = vi.fn();
    const createHook = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: createNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated,
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );
    await waitFor(() => expect(createHook.result.current.activeId).toBe('wf-guard'));

    let createPromise!: Promise<void>;
    act(() => {
      createPromise = createHook.result.current.createNewWorkflow({ name: 'New WF' });
    });
    createHook.unmount();
    resolveCreate(makeWorkflow({ id: 'wf-new', name: 'New WF' }));
    await createPromise;
    expect(createNotify).not.toHaveBeenCalled();
    expect(onWorkflowCreated).not.toHaveBeenCalled();

    // saveDraft: session reset mid-flight suppresses error toast
    const saveNotify = vi.fn();
    const saveHook = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: saveNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );
    await waitFor(() => expect(saveHook.result.current.activeId).toBe('wf-guard'));

    let savePromise!: Promise<boolean>;
    act(() => {
      savePromise = saveHook.result.current.saveDraft();
    });
    resetActiveJobsStore();
    let saveOk = true;
    await act(async () => {
      resolveSave(jsonResponse({ error: 'stale save error' }, 500));
      saveOk = await savePromise;
    });
    expect(saveOk).toBe(false);
    expect(saveNotify).not.toHaveBeenCalled();
    saveHook.unmount();

    // rotateWebhookToken: session reset mid-flight suppresses success toast
    const rotateNotify = vi.fn();
    const rotateHook = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: rotateNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );
    await waitFor(() => expect(rotateHook.result.current.activeId).toBe('wf-guard'));

    let rotatePromise!: Promise<void>;
    act(() => {
      rotatePromise = rotateHook.result.current.rotateWebhookToken();
    });
    await user.click(await screen.findByRole('button', { name: '确认重置' }));
    resetActiveJobsStore();
    await act(async () => {
      resolveRotate({ ...wf, webhook_token: 'stale-rotated-token' });
      await rotatePromise;
    });
    expect(rotateNotify).not.toHaveBeenCalled();
    rotateHook.unmount();

    // deleteCurrentWorkflow: unmount mid-flight suppresses error toast
    const deleteNotify = vi.fn();
    const deleteHook = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: vi.fn(),
          notify: deleteNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );
    await waitFor(() => expect(deleteHook.result.current.activeId).toBe('wf-guard'));

    let deletePromise!: Promise<void>;
    act(() => {
      deletePromise = deleteHook.result.current.deleteCurrentWorkflow();
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    deleteHook.unmount();
    resolveDelete(jsonResponse({ error: 'stale delete error' }, 500));
    await deletePromise;
    expect(deleteNotify).not.toHaveBeenCalled();
  });

  it('guards runCurrentWorkflow on unmount/session reset and aborts post-run listWorkflows on unmount', async () => {
    resetActiveJobsStore();
    const wf = makeWorkflow({ id: 'wf-run-guard', name: 'Run Guard Flow' });
    let listWorkflowsCalls = 0;
    let resolvePostRunList!: (value: WorkflowDefinition[]) => void;

    installFetchRouter({
      'GET /api/workflows': () => {
        listWorkflowsCalls += 1;
        if (listWorkflowsCalls === 1) return [wf];
        return new Promise<WorkflowDefinition[]>((resolve) => {
          resolvePostRunList = resolve;
        });
      },
      'GET /api/workflows/wf-run-guard/runs': () => [],
      'POST /api/workflows/wf-run-guard/run': () =>
        makeRun({
          id: 'run-sync-1',
          workflow_id: 'wf-run-guard',
          status: 'success',
          summary: 'ok',
        }),
    });

    const notify = vi.fn();
    const onTriggerJobPoll = vi.fn();
    const { result, unmount } = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll,
          notify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => expect(result.current.activeId).toBe('wf-run-guard'));

    let runPromise!: Promise<void>;
    act(() => {
      runPromise = result.current.runCurrentWorkflow();
    });

    await waitFor(() => {
      expect(listWorkflowsCalls).toBe(2);
    });

    const fetchCalls = vi.mocked(globalThis.fetch).mock.calls;
    const listInit = fetchCalls[fetchCalls.length - 1]?.[1] as RequestInit | undefined;
    expect(listInit?.signal).toBeDefined();
    expect(listInit?.signal?.aborted).toBe(false);

    onTriggerJobPoll.mockClear();
    unmount();
    expect(listInit?.signal?.aborted).toBe(true);

    resolvePostRunList([wf]);
    await runPromise;
    expect(onTriggerJobPoll).not.toHaveBeenCalled();

    // Session reset while POST /run is in flight suppresses toast, job poll, and async run polling
    let resolveInFlightRun!: (value: WorkflowRunRecord) => void;
    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-run-guard/runs': () => [],
      'POST /api/workflows/wf-run-guard/run': () =>
        new Promise<WorkflowRunRecord>((resolve) => {
          resolveInFlightRun = resolve;
        }),
    });

    const staleNotify = vi.fn();
    const staleJobPoll = vi.fn();
    const staleHook = renderHook(
      () =>
        useWorkflowsPersistence({
          onTriggerJobPoll: staleJobPoll,
          notify: staleNotify,
          onResetSelection: vi.fn(),
          onWorkflowCreated: vi.fn(),
          onShowRuns: vi.fn(),
        }),
      { wrapper }
    );
    await waitFor(() => expect(staleHook.result.current.activeId).toBe('wf-run-guard'));

    let staleRunPromise!: Promise<void>;
    act(() => {
      staleRunPromise = staleHook.result.current.runCurrentWorkflow();
    });
    resetActiveJobsStore();
    await act(async () => {
      resolveInFlightRun(
        makeRun({ id: 'run-stale-bg', workflow_id: 'wf-run-guard', status: 'running' })
      );
      await staleRunPromise;
    });
    expect(staleNotify).not.toHaveBeenCalled();
    expect(staleJobPoll).not.toHaveBeenCalled();
    staleHook.unmount();
  });

  it('keeps polling while pre-persisted async run status is still running and finalizes on terminal status', async () => {
    vi.useFakeTimers();
    try {
      const notify = vi.fn();
      const onShowRuns = vi.fn();
      const onTriggerJobPoll = vi.fn();
      let wf = makeWorkflow({ id: 'wf-1', name: 'Checkpoint Poll Flow', last_status: '' });
      let runListCalls = 0;

      const calls = installFetchRouter({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-1/runs': () => {
          runListCalls += 1;
          if (runListCalls === 1) return [];
          if (runListCalls === 2) {
            return [
              makeRun({
                id: 'run-cp-1',
                workflow_id: 'wf-1',
                status: 'running',
                duration_ms: 0,
                summary: '工作流执行中（已记录节点：成功 0 / 失败 0 / 跳过 0）',
                node_runs: [],
              }),
            ];
          }
          if (runListCalls === 3) {
            return [
              makeRun({
                id: 'run-cp-1',
                workflow_id: 'wf-1',
                status: 'running',
                duration_ms: 520,
                summary: '工作流执行中（已记录节点：成功 1 / 失败 0 / 跳过 0）',
                node_runs: [
                  {
                    node_id: 'n1',
                    kind: 'trigger_manual',
                    label: '手动触发',
                    status: 'success',
                    duration_ms: 10,
                    summary: 'ok',
                    strm_created: 0,
                    strm_deleted: 0,
                    changed_count: 0,
                  },
                ],
              }),
            ];
          }
          wf = { ...wf, last_status: 'success: 成功 2 / 失败 0 / 跳过 0（1200ms）' };
          return [
            makeRun({
              id: 'run-cp-1',
              workflow_id: 'wf-1',
              status: 'success',
              duration_ms: 1200,
              summary: '成功 2 / 失败 0 / 跳过 0（1200ms）',
            }),
          ];
        },
        'POST /api/workflows/wf-1/run': () =>
          makeRun({
            id: 'run-cp-1',
            workflow_id: 'wf-1',
            status: 'running',
            duration_ms: 0,
            summary: '工作流已在后台启动，关闭页面也不会中断',
            node_runs: [],
          }),
      });

      const { result } = renderHook(
        () =>
          useWorkflowsPersistence({
            onTriggerJobPoll,
            notify,
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onShowRuns,
          }),
        { wrapper }
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      notify.mockClear();

      // Poll #1 at 1000ms observes pre-persisted running row: updates live runs, does not complete.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(result.current.runs[0]?.id).toBe('run-cp-1');
      expect(result.current.runs[0]?.status).toBe('running');
      expect(onShowRuns).not.toHaveBeenCalled();
      expect(notify).not.toHaveBeenCalled();

      // Poll #2 at +1500ms observes running row with 1 checkpointed node: still polling.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1500);
      });
      expect(result.current.runs[0]?.node_runs).toHaveLength(1);
      expect(onShowRuns).not.toHaveBeenCalled();
      expect(notify).not.toHaveBeenCalled();

      // Poll #3 at +2000ms observes terminal success status: completes polling and notifies.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(result.current.activeRun?.id).toBe('run-cp-1');
      expect(result.current.activeRun?.status).toBe('success');
      expect(result.current.workflows[0]?.last_status).toContain('成功 2');
      expect(onShowRuns).toHaveBeenCalledTimes(1);
      expect(notify).toHaveBeenCalledWith(
        'success',
        '工作流「Checkpoint Poll Flow」运行完成：成功 2 / 失败 0 / 跳过 0（1200ms）'
      );

      const pollCountAfterDone = calls.filter(
        (c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs'
      ).length;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20000);
      });
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/workflows/wf-1/runs')
      ).toHaveLength(pollCountAfterDone);
    } finally {
      vi.useRealTimers();
    }
  });
});
