import { useEffect, useRef, useState } from 'react';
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
  onTestingChange?: (testing: boolean) => void;
}

export function WebhookSimulateTestSection({
  item,
  onTestingChange,
}: WebhookSimulateTestSectionProps) {
  const [testPath, setTestPath] = useState(DEFAULT_WEBHOOK_TEST_PATH);
  const [testAction, setTestAction] = useState(DEFAULT_WEBHOOK_TEST_ACTION);
  const [testing, setTesting] = useState(false);
  const mountedRef = useRef(true);
  const testingRef = useRef(false);
  const onTestingChangeRef = useRef(onTestingChange);
  onTestingChangeRef.current = onTestingChange;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      onTestingChangeRef.current?.(false);
    };
  }, []);

  const handleSimulatePush = async () => {
    if (testingRef.current) return;
    testingRef.current = true;
    setTesting(true);
    onTestingChangeRef.current?.(true);
    try {
      const res = await integrationsApi.testOutboundWebhook(item, testPath, testAction);
      if (mountedRef.current) {
        notify('success', res.results.join(' | '));
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      testingRef.current = false;
      if (mountedRef.current) {
        setTesting(false);
        onTestingChangeRef.current?.(false);
      }
    }
  };

  return (
    <FormRow label="模拟推送测试" group>
      <div className="flex gap-1.5">
        <select
          aria-label="模拟测试事件动作"
          value={testAction}
          disabled={testing}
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
          disabled={testing}
          onChange={(e) => setTestPath(e.target.value)}
          className={`${inputCls} font-mono text-xs flex-1`}
        />
        <button
          type="button"
          disabled={testing}
          aria-busy={testing}
          onClick={() => void handleSimulatePush()}
          className={btnSecondaryCls}
        >
          {testing ? '发送中...' : '发送'}
        </button>
      </div>
    </FormRow>
  );
}
