import { TELEGRAM_EVENT_SCENARIOS } from './telegram-templates/mockScenarios';
import {
  renderTelegramTemplateWithVars,
  resolveInlineButtonsWithVars,
  type PreviewInlineButton,
  type TelegramTemplateEventKey,
} from './telegram-templates/templateEngine';

export {
  TELEGRAM_EVENT_SCENARIO_META,
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  cloneInlineButtonRows,
  getBlankTemplate,
  getDefaultInlineButtons,
  getPresetTemplate,
  inlineButtonsEqual,
  normalizeTelegramParseMode,
  renderTelegramTemplateWithVars,
  resolveIfBlocks,
  resolveInlineButtonsWithVars,
  type PreviewInlineButton,
  type TelegramRenderMode,
  type TelegramScenarioMeta,
  type TelegramScenarioSpec,
  type TelegramTemplateEventKey,
  type TelegramVariableSpec,
} from './telegram-templates/templateEngine';
export { TELEGRAM_EVENT_VARIABLES } from './telegram-templates/variableCatalog';
export { TELEGRAM_EVENT_SCENARIOS } from './telegram-templates/mockScenarios';

export function renderTelegramTemplatePreview(
  template: string,
  event: TelegramTemplateEventKey,
  scenarioKey?: string
): string {
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const scenario = scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0];
  return renderTelegramTemplateWithVars(template, scenario.sampleVars);
}

export function resolveInlineButtonsPreview(
  rows: PreviewInlineButton[][],
  event: TelegramTemplateEventKey,
  scenarioKey?: string
): PreviewInlineButton[][] {
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const scenario = scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0];
  return resolveInlineButtonsWithVars(rows, scenario.sampleVars);
}
