import { useCallback } from 'react';
import { notify } from '../../stores/toastStore';
import type { AppConfig } from '../../types/config';
import type { WorkflowDefinition } from '../../types/workflows';
import { copyToClipboard } from '../../utils/clipboard';
import type { CommitHistoryOptions } from './useWorkflowHistory';
import { buildWebhookTriggerUrl } from './workflowEditorHelpers';

export interface UseWorkflowStudioActionsOptions {
  draft: WorkflowDefinition | null;
  config: AppConfig | null;
  revealedTokens: Record<string, string>;
  commitHistory: (
    updater: (prev: WorkflowDefinition) => WorkflowDefinition,
    options?: CommitHistoryOptions
  ) => void;
  loadRuns: (workflowId: string) => Promise<void>;
}

export function useWorkflowStudioActions({
  draft,
  config,
  revealedTokens,
  commitHistory,
  loadRuns,
}: UseWorkflowStudioActionsOptions) {
  const visibleWebhookToken = draft ? revealedTokens[draft.id] || draft.webhook_token || '' : '';
  const webhookUrl =
    draft && config
      ? buildWebhookTriggerUrl(
          config.server.public_url,
          window.location.origin,
          draft.id,
          visibleWebhookToken
        )
      : '';

  const handleNameChange = useCallback(
    (name: string) => {
      commitHistory((prev) => ({ ...prev, name }), { coalesceKey: 'workflow:name' });
    },
    [commitHistory]
  );

  const handleEnabledChange = useCallback(
    (enabled: boolean) => {
      commitHistory((prev) => ({ ...prev, enabled }));
    },
    [commitHistory]
  );

  const handleDescriptionChange = useCallback(
    (description: string) => {
      commitHistory((prev) => ({ ...prev, description }), {
        coalesceKey: 'workflow:description',
      });
    },
    [commitHistory]
  );

  const handleRefreshRuns = useCallback(() => {
    if (!draft) return;
    void loadRuns(draft.id);
  }, [draft, loadRuns]);

  const handleCopyWebhook = useCallback(
    (msg: string) => {
      void copyToClipboard(webhookUrl).then((ok) => {
        if (ok) {
          notify('success', msg);
        } else {
          notify('error', '复制 Webhook 地址失败，请手动复制');
        }
      });
    },
    [webhookUrl]
  );

  return {
    visibleWebhookToken,
    webhookUrl,
    handleNameChange,
    handleEnabledChange,
    handleDescriptionChange,
    handleRefreshRuns,
    handleCopyWebhook,
  };
}
