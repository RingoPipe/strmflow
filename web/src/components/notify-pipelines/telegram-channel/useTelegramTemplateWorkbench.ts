import { useCallback, useEffect, useMemo, useState } from 'react';
import { highlightTelegramTemplate } from '../telegramCodeHighlight';
import {
  TELEGRAM_EVENT_SCENARIO_META,
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  getDefaultInlineButtons,
  getPresetTemplate,
  renderTelegramTemplateWithVars,
  resolveInlineButtonsWithVars,
  type TelegramScenarioSpec,
  type TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import type { TelegramTemplateWorkbenchState } from './TelegramTemplateWorkbenchSection';

type ScenariosMap = Record<TelegramTemplateEventKey, TelegramScenarioSpec[]>;

let cachedScenariosMap: ScenariosMap | null = null;

export function useTelegramTemplateWorkbench(state: TelegramTemplateWorkbenchState) {
  const {
    activeEvent,
    parseMode,
    preset,
    customTemplates,
    customRichTemplates,
    customInlineButtons,
    savedTemplates,
    activeTemplateIds,
  } = state;

  const [scenarioMap, setScenarioMap] = useState<Record<string, string>>({});
  const [scenariosMap, setScenariosMap] = useState<ScenariosMap | null>(() => cachedScenariosMap);

  useEffect(() => {
    if (scenariosMap) return;
    let cancelled = false;
    void import('../telegram-templates/mockScenarios')
      .then((mod) => {
        cachedScenariosMap = mod.TELEGRAM_EVENT_SCENARIOS;
        if (!cancelled) {
          setScenariosMap(mod.TELEGRAM_EVENT_SCENARIOS);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [scenariosMap]);

  const activeModeMeta =
    TELEGRAM_PARSE_MODES.find((m) => m.value === parseMode) ?? TELEGRAM_PARSE_MODES[0];

  const eventSavedTemplates = useMemo(
    () => savedTemplates.filter((t) => !t.event || t.event === activeEvent),
    [savedTemplates, activeEvent]
  );
  const activeSavedTemplateId = activeTemplateIds[activeEvent] ?? '';
  const activeSavedTemplate = useMemo(
    () => eventSavedTemplates.find((t) => t.id === activeSavedTemplateId) ?? null,
    [eventSavedTemplates, activeSavedTemplateId]
  );

  const hasCustomStd = Boolean(customTemplates[activeEvent]?.trim());
  const hasCustomRich = Boolean(customRichTemplates[activeEvent]?.trim());
  const hasCustomInlineButtons = customInlineButtons[activeEvent] !== undefined;

  const scenarioMetas = TELEGRAM_EVENT_SCENARIO_META[activeEvent];
  const activeScenarioKey = scenarioMap[activeEvent] ?? scenarioMetas[0]?.key ?? 'single';
  const loadedScenarios = scenariosMap?.[activeEvent];
  const activeScenario = useMemo(
    () => loadedScenarios?.find((s) => s.key === activeScenarioKey) ?? loadedScenarios?.[0] ?? null,
    [loadedScenarios, activeScenarioKey]
  );

  const selectScenario = useCallback(
    (scenarioKey: string) => {
      setScenarioMap((prev) => ({ ...prev, [activeEvent]: scenarioKey }));
    },
    [activeEvent]
  );

  const effectiveTpl = useMemo(() => {
    if (parseMode === 'rich') {
      if (customRichTemplates[activeEvent]?.trim()) return customRichTemplates[activeEvent];
      if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
      return getPresetTemplate(preset, activeEvent, 'rich');
    }
    if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
    return getPresetTemplate(preset, activeEvent, 'standard');
  }, [parseMode, preset, activeEvent, customTemplates, customRichTemplates]);

  const highlightedTemplate = useMemo(
    () => highlightTelegramTemplate(effectiveTpl),
    [effectiveTpl]
  );

  const previewHtml = useMemo(() => {
    if (!activeScenario) return '';
    return renderTelegramTemplateWithVars(effectiveTpl, activeScenario.sampleVars);
  }, [effectiveTpl, activeScenario]);

  const previewButtons = useMemo(() => {
    if (!activeScenario) return [];
    const rawRows = customInlineButtons[activeEvent] ?? getDefaultInlineButtons(activeEvent);
    return resolveInlineButtonsWithVars(rawRows, activeScenario.sampleVars);
  }, [customInlineButtons, activeEvent, activeScenario]);

  const eventLabel =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === activeEvent)?.label ?? '实时同步';
  const activePresetMeta = TELEGRAM_TEMPLATE_PRESETS.find((p) => p.id === preset);
  const presetName = activePresetMeta?.name ?? '精简卡片（推荐）';
  const presetDesc = activePresetMeta?.desc;

  return {
    activeModeMeta,
    eventSavedTemplates,
    activeSavedTemplateId,
    activeSavedTemplate,
    hasCustomStd,
    hasCustomRich,
    hasCustomInlineButtons,
    scenarioMetas,
    activeScenarioKey,
    activeScenario,
    selectScenario,
    highlightedTemplate,
    previewHtml,
    previewButtons,
    eventLabel,
    presetName,
    presetDesc,
  };
}
