import { useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import { useConfirm } from '../ui/confirmContext';
import { buildCreateWorkflowRequest, replaceWorkflowInList } from './workflowPersistenceHelpers';

interface UseWorkflowLifecycleMutationsOptions {
  workflowsCount: number;
  draft: WorkflowDefinition | null;
  dirty: boolean;
  activeIdRef?: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  isSessionActive: (sessionEpoch: number) => boolean;
  setWorkflows: Dispatch<SetStateAction<WorkflowDefinition[]>>;
  markSaved: (saved: WorkflowDefinition) => void;
  loadWorkflows: (preferId?: string) => Promise<void>;
  cancelRunPolling: () => void;
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onRevealToken: (workflowId: string, token: string) => void;
}

export function useWorkflowLifecycleMutations({
  workflowsCount,
  draft,
  dirty,
  activeIdRef,
  mountedRef,
  isSessionActive,
  setWorkflows,
  markSaved,
  loadWorkflows,
  cancelRunPolling,
  onResetSelection,
  onWorkflowCreated,
  onRevealToken,
}: UseWorkflowLifecycleMutationsOptions) {
  const [saving, setSaving] = useState(false);
  const creatingRef = useRef(false);
  const savingRef = useRef(false);
  const deletingRef = useRef(false);
  const confirmDialog = useConfirm();

  const createNewWorkflow = async (template?: Partial<WorkflowDefinition>) => {
    if (creatingRef.current) return;
    creatingRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    try {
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
      const created = await workflowsApi.createWorkflow(
        buildCreateWorkflowRequest(template, workflowsCount)
      );
      if (!isSessionActive(sessionEpoch)) return;
      onWorkflowCreated();
      onResetSelection();
      if (created.webhook_token) {
        onRevealToken(created.id, created.webhook_token);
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
    } finally {
      creatingRef.current = false;
    }
  };

  const saveDraft = async (): Promise<boolean> => {
    if (!draft || savingRef.current) return false;
    savingRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    setSaving(true);
    try {
      const saved = await workflowsApi.updateWorkflow(targetId, draft);
      if (!isSessionActive(sessionEpoch)) return false;
      if (!activeIdRef || activeIdRef.current === targetId) {
        markSaved(saved);
      }
      setWorkflows((prev) => replaceWorkflowInList(prev, saved));
      notify('success', '工作流已保存');
      return true;
    } catch (e: unknown) {
      if (!isSessionActive(sessionEpoch)) return false;
      notify('error', getErrorMessage(e));
      return false;
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const deleteCurrentWorkflow = async () => {
    if (!draft || deletingRef.current) return;
    deletingRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    try {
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
          onResetSelection();
          notify('info', '已删除工作流');
          await loadWorkflows();
        },
        (type, msg) => {
          if (isSessionActive(sessionEpoch)) {
            notify(type, msg);
          }
        }
      );
    } finally {
      deletingRef.current = false;
    }
  };

  return {
    saving,
    createNewWorkflow,
    saveDraft,
    deleteCurrentWorkflow,
  };
}
