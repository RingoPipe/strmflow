import {
  useCallback,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import { useConfirm } from '../ui/confirmContext';
import {
  buildCreateWorkflowRequest,
  formatRunCompletedNotice,
  replaceWorkflowInList,
} from './workflowPersistenceHelpers';

interface UseWorkflowMutationsOptions {
  workflowsCount: number;
  draft: WorkflowDefinition | null;
  dirty: boolean;
  activeIdRef: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  isSessionActive: (sessionEpoch: number) => boolean;
  setWorkflows: Dispatch<SetStateAction<WorkflowDefinition[]>>;
  markSaved: (saved: WorkflowDefinition) => void;
  loadWorkflows: (preferId?: string) => Promise<void>;
  loadRuns: (wfId: string) => Promise<void>;
  setActiveRunId: Dispatch<SetStateAction<string>>;
  cancelRunPolling: () => void;
  startRunPolling: (wfId: string, wfName: string, runId: string) => void;
  clearJobPollTimer: () => void;
  scheduleJobPoll: (sessionEpoch: number, delayMs?: number) => void;
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onShowRuns: () => void;
}

export function useWorkflowMutations({
  workflowsCount,
  draft,
  dirty,
  activeIdRef,
  mountedRef,
  isSessionActive,
  setWorkflows,
  markSaved,
  loadWorkflows,
  loadRuns,
  setActiveRunId,
  cancelRunPolling,
  startRunPolling,
  clearJobPollTimer,
  scheduleJobPoll,
  onResetSelection,
  onWorkflowCreated,
  onShowRuns,
}: UseWorkflowMutationsOptions) {
  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(false);
  const [rotatingToken, setRotatingToken] = useState(false);
  const [revealedTokens, setRevealedTokens] = useState<Record<string, string>>({});
  const runRefreshAbortRef = useRef<AbortController | null>(null);
  const confirmDialog = useConfirm();

  const abortRunRefresh = useCallback(() => {
    runRefreshAbortRef.current?.abort();
  }, []);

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
    try {
      const created = await workflowsApi.createWorkflow(
        buildCreateWorkflowRequest(template, workflowsCount)
      );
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
      setWorkflows((prev) => replaceWorkflowInList(prev, saved));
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
    setRunning(true);
    scheduleJobPoll(sessionEpoch);
    try {
      const rec = await workflowsApi.runWorkflow(targetId);
      if (!isSessionActive(sessionEpoch)) return;
      if (rec.status === 'running') {
        notify(
          'info',
          `工作流「${targetName}」已在后台启动，关闭页面也不会中断，可在运行日志和执行历史查看进度`
        );
        triggerJobPoll();
        if (isSessionActive(sessionEpoch) && activeIdRef.current === targetId) {
          startRunPolling(targetId, targetName, rec.id);
        }
      } else {
        const notice = formatRunCompletedNotice(targetName, rec);
        notify(notice.type, notice.message);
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
        triggerJobPoll();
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
    saving,
    running,
    rotatingToken,
    revealedTokens,
    createNewWorkflow,
    saveDraft,
    runCurrentWorkflow,
    rotateWebhookToken,
    deleteCurrentWorkflow,
    abortRunRefresh,
  };
}
