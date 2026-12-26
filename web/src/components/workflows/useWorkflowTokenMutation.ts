import { useCallback, useRef, useState, type MutableRefObject } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { useConfirm } from '../ui/confirmContext';

interface UseWorkflowTokenMutationOptions {
  draft: WorkflowDefinition | null;
  mountedRef: MutableRefObject<boolean>;
  isSessionActive: (sessionEpoch: number) => boolean;
}

export function useWorkflowTokenMutation({
  draft,
  mountedRef,
  isSessionActive,
}: UseWorkflowTokenMutationOptions) {
  const [rotatingToken, setRotatingToken] = useState(false);
  const rotatingRef = useRef(false);
  const [revealedTokens, setRevealedTokens] = useState<Record<string, string>>({});
  const confirmDialog = useConfirm();

  const revealToken = useCallback((workflowId: string, token: string) => {
    setRevealedTokens((prev) => ({ ...prev, [workflowId]: token }));
  }, []);

  const rotateWebhookToken = async () => {
    if (!draft || rotatingRef.current) return;
    rotatingRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    const targetId = draft.id;
    let startedRotate = false;
    try {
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
      startedRotate = true;
      setRotatingToken(true);
      const updated = await workflowsApi.rotateWorkflowToken(targetId);
      if (!isSessionActive(sessionEpoch)) return;
      if (updated.webhook_token) {
        revealToken(targetId, updated.webhook_token);
      }
      notify('success', '已重置 Webhook 密钥，新密钥仅展示一次，请立即复制保存');
    } catch (e: unknown) {
      if (!isSessionActive(sessionEpoch)) return;
      notify('error', getErrorMessage(e));
    } finally {
      rotatingRef.current = false;
      if (startedRotate && mountedRef.current) {
        setRotatingToken(false);
      }
    }
  };

  return {
    rotatingToken,
    revealedTokens,
    revealToken,
    rotateWebhookToken,
  };
}
