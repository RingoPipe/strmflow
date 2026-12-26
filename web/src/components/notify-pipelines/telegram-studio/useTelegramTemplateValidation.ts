import { useEffect, useState } from 'react';
import { integrationsApi, type TelegramTemplateValidationResult } from '../../../api/integrations';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import { normalizeTelegramValidationResult } from '../validationHelpers';

export function useTelegramTemplateValidation(params: {
  open: boolean;
  event: TelegramTemplateEventKey;
  preset: string;
  stdDraft: string;
  richDraft: string;
}) {
  const { open, event, preset, stdDraft, richDraft } = params;
  const [validating, setValidating] = useState(false);
  const [validationError, setValidationError] = useState('');
  const [validation, setValidation] = useState<TelegramTemplateValidationResult | null>(null);

  useEffect(() => {
    if (!open) {
      setValidating(false);
      setValidationError('');
      setValidation(null);
      return;
    }
    let cancelled = false;
    const controller = new AbortController();
    setValidating(true);
    setValidationError('');
    const timer = window.setTimeout(async () => {
      try {
        const res = await integrationsApi.validateTelegramTemplate(
          {
            event,
            preset,
            standard_template: stdDraft,
            rich_html: richDraft,
          },
          { signal: controller.signal }
        );
        if (!cancelled) {
          const normalized = normalizeTelegramValidationResult(res);
          if (normalized) {
            setValidation(normalized);
            setValidationError('');
          } else {
            setValidation(null);
            setValidationError('校验接口返回格式异常，请稍后重试');
          }
        }
      } catch (err) {
        if (!cancelled) {
          setValidation(null);
          setValidationError(err instanceof Error ? err.message : '模板校验请求失败，请稍后重试');
        }
      } finally {
        if (!cancelled) setValidating(false);
      }
    }, 280);
    return () => {
      cancelled = true;
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [open, event, preset, stdDraft, richDraft]);

  return { validating, validationError, validation };
}
