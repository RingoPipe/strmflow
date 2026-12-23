import { useMemo } from 'react';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_TEMPLATE_EVENTS,
  getDefaultInlineButtons,
  getPresetTemplate,
  type TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import type { TelegramConfig } from '../types';

export function useTelegramStudioDefaults(
  event: TelegramTemplateEventKey,
  telegramConfig: TelegramConfig
) {
  const preset = telegramConfig.template_preset || 'compact';
  const eventMeta =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === event) ?? TELEGRAM_TEMPLATE_EVENTS[0];
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const variables = TELEGRAM_EVENT_VARIABLES[event];

  const defaultStd = useMemo(() => getPresetTemplate(preset, event, 'standard'), [preset, event]);
  const defaultRich = useMemo(() => getPresetTemplate(preset, event, 'rich'), [preset, event]);
  const defaultButtons = useMemo(() => getDefaultInlineButtons(event), [event]);

  return {
    preset,
    eventMeta,
    scenarios,
    variables,
    defaultStd,
    defaultRich,
    defaultButtons,
  };
}
