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
import { formatRunCompletedNotice } from './workflowPersistenceHelpers';

interface UseWorkflowRunMutationOptions {
  draft: WorkflowDefinition | null;
  dirty: boolean;
  activeIdRef: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  isSessionActive: (sessionEpoch: number) => boolean;
  setWorkflows: Dispatch<SetStateAction<WorkflowDefinition[]>>;
  saveDraft: () => Promise<boolean>;
  loadRuns: (wfId: string) => Promise<void>;
  setActiveRunId: Dispatch<SetStateAction<string>>;
  cancelRunPolling: () => void;
  startRunPolling: (wfId: string, wfName: string, runId: string) => void;
  clearJobPollTimer: () => void;
  scheduleJobPoll: (sessionEpoch: number, delayMs?: number) => void;
  onShowRuns: () => void;
}

export function useWorkflowRunMutation({
  draft,
  dirty,
  activeIdRef,
  mountedRef,
  isSessionActive,
  setWorkflows,
  saveDraft,
  loadRuns,
  setActiveRunId,
  cancelRunPolling,
  startRunPolling,
  clearJobPollTimer,
  scheduleJobPoll,
  onShowRuns,
}: UseWorkflowRunMutationOptions) {
  const [running, setRunning] = useState(false);
  const runningRef = useRef(false);
  const runRefreshAbortRef = useRef<AbortController | null>(null);

  const abortRunRefresh = useCallback(() => {
    runRefreshAbortRef.current?.abort();
    runRefreshAbortRef.current = null;
  }, []);

  const runCurrentWorkflow = async () => {
    if (!draft || runningRef.current) return;
    runningRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    const targetName = draft.name;
    let startedRun = false;
    try {
      if (dirty) {
        const ok = await saveDraft();
        if (!ok || !isSessionActive(sessionEpoch) || activeIdRef.current !== targetId) return;
      }
      startedRun = true;
      setRunning(true);
      scheduleJobPoll(sessionEpoch);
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
      runningRef.current = false;
      if (startedRun) {
        clearJobPollTimer();
        if (mountedRef.current) {
          setRunning(false);
        }
        if (isSessionActive(sessionEpoch)) {
          triggerJobPoll();
        }
      }
    }
  };

  return {
    running,
    runCurrentWorkflow,
    abortRunRefresh,
  };
}
