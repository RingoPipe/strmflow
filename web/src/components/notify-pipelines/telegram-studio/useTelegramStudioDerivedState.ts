import { useMemo } from 'react';
import type {
  TelegramTemplateDiagnostic,
  TelegramTemplateValidationResult,
} from '../../../api/integrations';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  inlineButtonsEqual,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
  type TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import { groupTemplateVariables, sanitizeButtonsDraft, type StudioTab } from './studioDraftHelpers';

interface UseTelegramStudioDerivedStateParams {
  open: boolean;
  event: TelegramTemplateEventKey;
  scenarios: (typeof TELEGRAM_EVENT_SCENARIOS)[TelegramTemplateEventKey];
  variables: (typeof TELEGRAM_EVENT_VARIABLES)[TelegramTemplateEventKey];
  scenarioKey: string;
  activeTab: StudioTab;
  previewCodeTab: 'standard' | 'rich';
  currentCode: string;
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
  validation: TelegramTemplateValidationResult | null;
}

export function useTelegramStudioDerivedState(params: UseTelegramStudioDerivedStateParams) {
  const {
    open,
    event,
    scenarios,
    variables,
    scenarioKey,
    activeTab,
    previewCodeTab,
    currentCode,
    stdDraft,
    richDraft,
    buttonsDraft,
    defaultStd,
    defaultRich,
    defaultButtons,
    validation,
  } = params;

  const groupedVariables = useMemo(() => groupTemplateVariables(variables), [variables]);
  const activeScenario = useMemo(
    () => scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0],
    [scenarios, scenarioKey]
  );

  const livePreviewHtml = useMemo(() => {
    const remote = validation?.previews?.find((p) => p.scenario === activeScenario.key);
    if (remote) return previewCodeTab === 'rich' ? remote.rich_html : remote.standard_html;
    return renderTelegramTemplatePreview(currentCode, event, activeScenario.key);
  }, [validation, activeScenario, previewCodeTab, currentCode, event]);

  const activeErrors = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation ? [] : activeTab === 'rich' ? validation.rich_errors : validation.standard_errors,
    [validation, activeTab]
  );

  const activeWarnings = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation ? [] : validation.warnings.filter((w) => !w.target || w.target === activeTab),
    [validation, activeTab]
  );

  return {
    groupedVariables,
    activeScenario,
    livePreviewHtml,
    activeErrors,
    activeWarnings,
    previewButtons: open
      ? resolveInlineButtonsPreview(buttonsDraft, event, activeScenario.key)
      : [],
    stdCustomized: stdDraft.trim() !== defaultStd.trim(),
    richCustomized: richDraft.trim() !== defaultRich.trim(),
    buttonsCustomized: !inlineButtonsEqual(sanitizeButtonsDraft(buttonsDraft), defaultButtons),
    totalButtonsCount: buttonsDraft.reduce((acc, row) => acc + row.length, 0),
    totalErrors: (validation?.standard_errors.length ?? 0) + (validation?.rich_errors.length ?? 0),
  };
}
