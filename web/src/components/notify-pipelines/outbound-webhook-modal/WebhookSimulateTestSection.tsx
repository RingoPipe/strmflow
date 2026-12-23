import { useState } from 'react';
import { integrationsApi } from '../../../api/integrations';
import { notify } from '../../../stores/toastStore';
import type { OutboundWebhookConfig } from '../../../types/config';
import { getErrorMessage } from '../../../utils/error';
import { FormRow } from '../../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { DEFAULT_WEBHOOK_TEST_ACTION, DEFAULT_WEBHOOK_TEST_PATH } from '../helpers';
import { WEBHOOK_TEST_ACTION_OPTIONS } from './types';

interface WebhookSimulateTestSectionProps {
  item: OutboundWebhookConfig;
}

export function WebhookSimulateTestSection({ item }: WebhookSimulateTestSectionProps) {
  const [testPath, setTestPath] = useState(DEFAULT_WEBHOOK_TEST_PATH);
  const [testAction, setTestAction] = useState(DEFAULT_WEBHOOK_TEST_ACTION);

  const handleSimulatePush = async () => {
    try {
      const res = await integrationsApi.testOutboundWebhook(item, testPath, testAction);
      notify('success', res.results.join(' | '));
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  return (
    <FormRow label="模拟推送测试" group>
      <div className="flex gap-1.5">
        <select
          aria-label="模拟测试事件动作"
          value={testAction}
          onChange={(e) => setTestAction(e.target.value)}
          className={`${selectCls} w-28`}
        >
          {WEBHOOK_TEST_ACTION_OPTIONS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        <input
          aria-label="模拟测试文件路径"
          value={testPath}
          onChange={(e) => setTestPath(e.target.value)}
          className={`${inputCls} font-mono text-xs flex-1`}
        />
        <button type="button" onClick={handleSimulatePush} className={btnSecondaryCls}>
          发送
        </button>
      </div>
    </FormRow>
  );
}
