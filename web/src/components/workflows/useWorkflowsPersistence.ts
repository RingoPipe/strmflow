import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord } from '../../types';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import { useConfirm } from '../ui/confirmContext';
import type { WorkflowNotifyFn } from './types';
import { useWorkflowHistory } from './useWorkflowHistory';
import { buildBlankWorkflowPayload } from './workflowEditorHelpers';

interface UseWorkflowsPersistenceOptions {
  onTriggerJobPoll: () => void;
  notify: WorkflowNotifyFn;
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onShowRuns: () => void;
}

const ASYNC_RUN_POLL_DELAYS_MS = [
  1000, 1500, 2000, 3000, 4000, 5000, 5000, 5000, 5000, 5000, 5000, 5000,
] as const;

export function useWorkflowsPersistence({
  onTriggerJobPoll,
  notify,
  onResetSelection,
  onWorkflowCreated,
  onShowRuns,
}: UseWorkflowsPersistenceOptions) {
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [loadingWorkflows, setLoadingWorkflows] = useState(true);
  const [activeId, setActiveId] = useState<string>('');
  const activeIdRef = useRef<string>(activeId);
  activeIdRef.current = activeId;
  const {
    draft,
    dirty,
    canUndo,
    canRedo,
    reset: resetHistory,
    commit: commitHistory,
    updatePresent,
    markSaved,
    undo,
    redo,
  } = useWorkflowHistory();

  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(false);
  const [rotatingToken, setRotatingToken] = useState(false);
  const [revealedTokens, setRevealedTokens] = useState<Record<string, string>>({});

  const confirmDialog = useConfirm();
  const [runs, setRuns] = useState<WorkflowRunRecord[]>([]);
  const [loadingRuns, setLoadingRuns] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string>('');
  const runsAbortRef = useRef<AbortController | null>(null);
  const workflowsAbortRef = useRef<AbortController | null>(null);
  const runPollAbortRef = useRef<AbortController | null>(null);
  const runRefreshAbortRef = useRef<AbortController | null>(null);
  const pendingRunTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const jobPollTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const runPollTokenRef = useRef(0);
  const mountedRef = useRef(true);
  const isSessionActive = useCallback(
    (sessionEpoch: number) => mountedRef.current && getActiveJobsSessionEpoch() === sessionEpoch,
    []
  );

  const clearJobPollTimer = useCallback(() => {
    if (jobPollTimerRef.current !== null) {
      clearTimeout(jobPollTimerRef.current);
      jobPollTimerRef.current = null;
    }
  }, []);

  const cancelRunPolling = useCallback(() => {
    runPollTokenRef.current += 1;
    if (pendingRunTimerRef.current !== null) {
      clearTimeout(pendingRunTimerRef.current);
      pendingRunTimerRef.current = null;
    }
    clearJobPollTimer();
    runPollAbortRef.current?.abort();
    runPollAbortRef.current = null;
  }, [clearJobPollTimer]);

  const startRunPolling = useCallback(
    (wfId: string, wfName: string, runId: string) => {
      const sessionEpoch = getActiveJobsSessionEpoch();
      const pollToken = ++runPollTokenRef.current;
      if (pendingRunTimerRef.current !== null) {
        clearTimeout(pendingRunTimerRef.current);
        pendingRunTimerRef.current = null;
      }
      runPollAbortRef.current?.abort();
      runPollAbortRef.current = null;

      const scheduleAttempt = (attempt: number) => {
        if (
          attempt >= ASYNC_RUN_POLL_DELAYS_MS.length ||
          !isSessionActive(sessionEpoch) ||
          pollToken !== runPollTokenRef.current ||
          activeIdRef.current !== wfId
        ) {
          return;
        }
        pendingRunTimerRef.current = setTimeout(() => {
          pendingRunTimerRef.current = null;
          void pollAttempt(attempt);
        }, ASYNC_RUN_POLL_DELAYS_MS[attempt]);
      };

      const pollAttempt = async (attempt: number) => {
        if (
          !isSessionActive(sessionEpoch) ||
          pollToken !== runPollTokenRef.current ||
          activeIdRef.current !== wfId
        ) {
          return;
        }
        const ctrl = new AbortController();
        runPollAbortRef.current = ctrl;
        try {
          const list = await workflowsApi.listWorkflowRuns(wfId, { signal: ctrl.signal });
          if (
            !isSessionActive(sessionEpoch) ||
            pollToken !== runPollTokenRef.current ||
            runPollAbortRef.current !== ctrl ||
            activeIdRef.current !== wfId
          ) {
            return;
          }
          const matched = list.find((r) => r.id === runId);
          if (matched) {
            runsAbortRef.current?.abort();
            runsAbortRef.current = null;
            setLoadingRuns(false);
            setRuns(list);
            if (matched.status === 'running') {
              scheduleAttempt(attempt + 1);
              return;
            }
            setActiveRunId(matched.id);
            onShowRuns();
            notify(
              matched.status === 'success' ? 'success' : 'info',
              `工作流「${wfName}」运行完成：${matched.summary}`
            );
            onTriggerJobPoll();
            try {
              const updatedWorkflows = await workflowsApi.listWorkflows({ signal: ctrl.signal });
              if (
                isSessionActive(sessionEpoch) &&
                pollToken === runPollTokenRef.current &&
                runPollAbortRef.current === ctrl
              ) {
                setWorkflows(updatedWorkflows);
              }
            } catch (refreshErr: unknown) {
              if (!isAbortError(refreshErr) && isSessionActive(sessionEpoch)) {
                notify('error', getErrorMessage(refreshErr));
              }
            }
            return;
          }
          scheduleAttempt(attempt + 1);
        } catch (e: unknown) {
          if (isAbortError(e)) return;
          if (
            isSessionActive(sessionEpoch) &&
            pollToken === runPollTokenRef.current &&
            runPollAbortRef.current === ctrl &&
            activeIdRef.current === wfId
          ) {
            scheduleAttempt(attempt + 1);
          }
        }
      };

      scheduleAttempt(0);
    },
    [isSessionActive, notify, onShowRuns, onTriggerJobPoll]
  );

  useUnsavedChangesGuard(dirty, {
    label: '工作流编排',
    title: '离开工作流编排',
    message: '当前工作流有未保存修改，确认离开吗？',
    confirmLabel: '放弃修改并离开',
    cancelLabel: '取消',
  });

  const loadRuns = useCallback(async (wfId: string) => {
    runsAbortRef.current?.abort();
    if (!wfId) {
      runsAbortRef.current = null;
      setRuns([]);
      setLoadingRuns(false);
      return;
    }
    const ctrl = new AbortController();
    runsAbortRef.current = ctrl;
    setLoadingRuns(true);
    try {
      const list = await workflowsApi.listWorkflowRuns(wfId, { signal: ctrl.signal });
      if (runsAbortRef.current !== ctrl || activeIdRef.current !== wfId) return;
      setRuns(list);
      setActiveRunId(list[0]?.id || '');
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      if (runsAbortRef.current === ctrl && activeIdRef.current === wfId) {
        setRuns([]);
      }
    } finally {
      if (runsAbortRef.current === ctrl) {
        setLoadingRuns(false);
      }
    }
  }, []);

  const loadWorkflows = useCallback(
    async (preferId?: string) => {
      workflowsAbortRef.current?.abort();
      const ctrl = new AbortController();
      workflowsAbortRef.current = ctrl;
      setLoadingWorkflows(true);
      try {
        const list = await workflowsApi.listWorkflows({ signal: ctrl.signal });
        if (workflowsAbortRef.current !== ctrl) return;
        setWorkflows(list);
        const target = list.find((w) => w.id === (preferId || activeId)) || list[0] || null;
        if (target) {
          activeIdRef.current = target.id;
          setActiveId(target.id);
          resetHistory(target);
          void loadRuns(target.id);
        } else {
          activeIdRef.current = '';
          setActiveId('');
          resetHistory(null);
          setRuns([]);
        }
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        notify('error', getErrorMessage(e));
      } finally {
        if (workflowsAbortRef.current === ctrl) {
          setLoadingWorkflows(false);
        }
      }
    },
    [activeId, loadRuns, notify, resetHistory]
  );

  const loadWorkflowsRef = useRef(loadWorkflows);
  loadWorkflowsRef.current = loadWorkflows;

  useEffect(() => {
    mountedRef.current = true;
    void loadWorkflowsRef.current();
    return () => {
      mountedRef.current = false;
      cancelRunPolling();
      runsAbortRef.current?.abort();
      workflowsAbortRef.current?.abort();
      runRefreshAbortRef.current?.abort();
    };
  }, [cancelRunPolling]);

  const activeRun = useMemo(
    () => runs.find((r) => r.id === activeRunId) || runs[0] || null,
    [runs, activeRunId]
  );

  const nodeRunMap = useMemo(() => {
    const m: Record<string, WorkflowNodeRun> = {};
    if (activeRun) {
      for (const nr of activeRun.node_runs) m[nr.node_id] = nr;
    }
    return m;
  }, [activeRun]);

  const selectWorkflow = async (wf: WorkflowDefinition) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    if (
      dirty &&
      !(await confirmDialog({
        title: '切换工作流',
        message: '当前工作流有未保存修改，确认切换吗？',
        confirmLabel: '放弃修改并切换',
      }))
    ) {
      return;
    }
    if (!isSessionActive(sessionEpoch)) return;
    cancelRunPolling();
    activeIdRef.current = wf.id;
    setActiveId(wf.id);
    resetHistory(wf);
    setRuns([]);
    setActiveRunId('');
    onResetSelection();
    void loadRuns(wf.id);
  };

  const createNewWorkflow = async (template?: Partial<WorkflowDefinition>) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    if (
      dirty &&
      !(await confirmDialog({
        title: '新建工作流',
        message: '当前工作流有未保存修改，确认放弃修改并新建吗？',
        confirmLabel: '放弃修改并新建',
      }))
    ) {
      return;
    }
    if (!isSessionActive(sessionEpoch)) return;
    cancelRunPolling();
    const payload = template || buildBlankWorkflowPayload(workflows.length);
    try {
      const created = await workflowsApi.createWorkflow({
        id: '',
        webhook_token: '',
        description: '',
        enabled: true,
        nodes: [],
        edges: [],
        ...payload,
      });
      if (!isSessionActive(sessionEpoch)) return;
      onWorkflowCreated();
      onResetSelection();
      if (created.webhook_token) {
        setRevealedTokens((prev) => ({ ...prev, [created.id]: created.webhook_token }));
        notify(
          'success',
          `已创建工作流「${created.name}」，Webhook 密钥仅展示一次，请及时复制保存`
        );
      } else {
        notify('success', `已创建工作流「${created.name}」`);
      }
      await loadWorkflows(created.id);
    } catch (e: unknown) {
      if (!isSessionActive(sessionEpoch)) return;
      notify('error', getErrorMessage(e));
    }
  };

  const saveDraft = async (): Promise<boolean> => {
    if (!draft) return false;
    const sessionEpoch = getActiveJobsSessionEpoch();
    setSaving(true);
    try {
      const saved = await workflowsApi.updateWorkflow(draft.id, draft);
      if (!isSessionActive(sessionEpoch)) return false;
      markSaved(saved);
      setWorkflows((prev) => prev.map((w) => (w.id === saved.id ? saved : w)));
      notify('success', '工作流已保存');
      return true;
    } catch (e: unknown) {
      if (!isSessionActive(sessionEpoch)) return false;
      notify('error', getErrorMessage(e));
      return false;
    } finally {
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const runCurrentWorkflow = async () => {
    if (!draft) return;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    const targetName = draft.name;
    if (dirty) {
      const ok = await saveDraft();
      if (!ok || !isSessionActive(sessionEpoch)) return;
    }
    clearJobPollTimer();
    setRunning(true);
    jobPollTimerRef.current = setTimeout(() => {
      jobPollTimerRef.current = null;
      if (!isSessionActive(sessionEpoch)) return;
      onTriggerJobPoll();
    }, 250);
    try {
      const rec = await workflowsApi.runWorkflow(targetId);
      if (!isSessionActive(sessionEpoch)) return;
      if (rec.status === 'running') {
        notify(
          'info',
          `工作流「${targetName}」已在后台启动，关闭页面也不会中断，可在运行日志和执行历史查看进度`
        );
        onTriggerJobPoll();
        if (isSessionActive(sessionEpoch) && activeIdRef.current === targetId) {
          startRunPolling(targetId, targetName, rec.id);
        }
      } else {
        notify(
          rec.status === 'success' ? 'success' : 'info',
          `工作流「${targetName}」运行完成：${rec.summary}`
        );
        if (activeIdRef.current === targetId) {
          cancelRunPolling();
          await loadRuns(targetId);
          if (!isSessionActive(sessionEpoch)) return;
          if (activeIdRef.current === targetId) {
            setActiveRunId(rec.id);
            onShowRuns();
          }
        }
        runRefreshAbortRef.current?.abort();
        const refreshCtrl = new AbortController();
        runRefreshAbortRef.current = refreshCtrl;
        const list = await workflowsApi.listWorkflows({ signal: refreshCtrl.signal });
        if (
          !isSessionActive(sessionEpoch) ||
          runRefreshAbortRef.current !== refreshCtrl ||
          refreshCtrl.signal.aborted
        ) {
          return;
        }
        setWorkflows(list);
      }
    } catch (e: unknown) {
      if (isAbortError(e) || !isSessionActive(sessionEpoch)) return;
      notify('error', getErrorMessage(e));
    } finally {
      clearJobPollTimer();
      if (mountedRef.current) {
        setRunning(false);
      }
      if (isSessionActive(sessionEpoch)) {
        onTriggerJobPoll();
      }
    }
  };

  const rotateWebhookToken = async () => {
    if (!draft) return;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    if (
      !(await confirmDialog({
        title: '重置 Webhook 密钥',
        message: '重置 Webhook 密钥后，旧触发地址将立即失效，确认继续吗？',
        confirmLabel: '确认重置',
      }))
    ) {
      return;
    }
    if (!isSessionActive(sessionEpoch)) return;
    setRotatingToken(true);
    try {
      const updated = await workflowsApi.rotateWorkflowToken(targetId);
      if (!isSessionActive(sessionEpoch)) return;
      if (updated.webhook_token) {
        setRevealedTokens((prev) => ({ ...prev, [targetId]: updated.webhook_token }));
      }
      notify('success', '已重置 Webhook 密钥，新密钥仅展示一次，请立即复制保存');
    } catch (e: unknown) {
      if (!isSessionActive(sessionEpoch)) return;
      notify('error', getErrorMessage(e));
    } finally {
      if (mountedRef.current) {
        setRotatingToken(false);
      }
    }
  };

  const deleteCurrentWorkflow = async () => {
    if (!draft) return;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    if (
      !(await confirmDialog({
        title: '删除工作流',
        message: `确认删除工作流「${draft.name}」？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    if (!isSessionActive(sessionEpoch)) return;
    cancelRunPolling();
    await runMutation(
      async () => {
        await workflowsApi.deleteWorkflow(targetId);
        if (!isSessionActive(sessionEpoch)) return;
        notify('info', '已删除工作流');
        await loadWorkflows();
      },
      (type, msg) => {
        if (isSessionActive(sessionEpoch)) {
          notify(type, msg);
        }
      }
    );
  };

  return {
    workflows,
    loadingWorkflows,
    activeId,
    draft,
    dirty,
    canUndo,
    canRedo,
    saving,
    running,
    rotatingToken,
    revealedTokens,
    runs,
    loadingRuns,
    activeRun,
    nodeRunMap,
    setActiveRunId,
    commitHistory,
    updatePresent,
    undo,
    redo,
    loadRuns,
    selectWorkflow,
    createNewWorkflow,
    saveDraft,
    runCurrentWorkflow,
    rotateWebhookToken,
    deleteCurrentWorkflow,
  };
}
