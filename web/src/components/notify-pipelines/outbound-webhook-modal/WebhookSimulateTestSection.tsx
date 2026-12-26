import { useEffect, useRef, useState } from 'react';
import { integrationsApi } from '../../../api/integrations';
import { notify } from '../../../stores/toastStore';
import type { OutboundWebhookConfig } from '../../../types/config';
import { getErrorMessage } from '../../../utils/error';
import { FormRow } from '../../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { DEFAULT_WEBHOOK_TEST_ACTION, DEFAULT_WEBHOOK_TEST_PATH } from '../helpers';
import {
  extractWebhookTestResults,
  sanitizeOutboundWebhookForSubmit,
  validateCustomHeaders,
  validateHttpEndpointUrl,
  validateTemplatePayload,
} from '../validationHelpers';
import { WEBHOOK_TEST_ACTION_OPTIONS } from './types';

interface WebhookSimulateTestSectionProps {
  item: OutboundWebhookConfig;
  onTestingChange?: (testing: boolean) => void;
}

interface SimulateFeedback {
  type: 'success' | 'error';
  message: string;
}

export function WebhookSimulateTestSection({
  item,
  onTestingChange,
}: WebhookSimulateTestSectionProps) {
  const [testPath, setTestPath] = useState(DEFAULT_WEBHOOK_TEST_PATH);
  const [testAction, setTestAction] = useState(DEFAULT_WEBHOOK_TEST_ACTION);
  const [testing, setTesting] = useState(false);
  const [feedback, setFeedback] = useState<SimulateFeedback | null>(null);
  const mountedRef = useRef(true);
  const testingRef = useRef(false);
  const requestSeqRef = useRef(0);
  const onTestingChangeRef = useRef(onTestingChange);
  onTestingChangeRef.current = onTestingChange;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestSeqRef.current += 1;
      onTestingChangeRef.current?.(false);
    };
  }, []);

  useEffect(() => {
    requestSeqRef.current += 1;
    testingRef.current = false;
    setTesting(false);
    setFeedback(null);
    onTestingChangeRef.current?.(false);
  }, [item.id]);

  const handleSimulatePush = async () => {
    if (testingRef.current) return;
    const preflightError =
      validateHttpEndpointUrl(item.url, { required: true, requiredMessage: '请填写接收 URL' }) ??
      validateCustomHeaders(item.headers) ??
      (item.format === 'custom_template'
        ? validateTemplatePayload(item.custom_body_template, {
            required: true,
            requiredMessage: '请填写自定义 Body 模板',
          })
        : undefined);
    if (preflightError) {
      setFeedback({ type: 'error', message: preflightError });
      notify('error', preflightError);
      return;
    }

    const seq = ++requestSeqRef.current;
    testingRef.current = true;
    setTesting(true);
    setFeedback(null);
    onTestingChangeRef.current?.(true);
    try {
      const sanitizedItem = sanitizeOutboundWebhookForSubmit(item);
      const res = await integrationsApi.testOutboundWebhook(sanitizedItem, testPath, testAction);
      if (!mountedRef.current || requestSeqRef.current !== seq) return;
      const parsed = extractWebhookTestResults(res);
      if (parsed.ok) {
        setFeedback({ type: 'success', message: parsed.message });
        notify('success', parsed.message);
      } else {
        setFeedback({ type: 'error', message: parsed.error });
        notify('error', parsed.error);
      }
    } catch (e: unknown) {
      if (!mountedRef.current || requestSeqRef.current !== seq) return;
      const message = getErrorMessage(e);
      setFeedback({ type: 'error', message });
      notify('error', message);
    } finally {
      if (requestSeqRef.current === seq) {
        testingRef.current = false;
        if (mountedRef.current) {
          setTesting(false);
          onTestingChangeRef.current?.(false);
        }
      }
    }
  };

  return (
    <FormRow label="模拟推送测试" group>
      <div className="space-y-1.5">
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
        {feedback && (
          <p
            role={feedback.type === 'error' ? 'alert' : 'status'}
            aria-live={feedback.type === 'error' ? 'assertive' : 'polite'}
            aria-atomic="true"
            className={`text-xs ${
              feedback.type === 'error' ? 'text-ink-danger' : 'text-ink-success'
            }`}
          >
            {feedback.message}
          </p>
        )}
      </div>
    </FormRow>
  );
}
