import type { AppConfig } from '../../types/config';
import { req } from '../client';

export interface TelegramTemplateDiagnostic {
  line: number;
  column: number;
  severity: 'error' | 'warning' | string;
  message: string;
  target?: 'standard' | 'rich' | string;
}

export interface TelegramStudioScenarioPreview {
  scenario: string;
  label: string;
  standard_html: string;
  rich_html: string;
  has_poster: boolean;
  has_buttons: boolean;
}

export interface TelegramTemplateValidationResult {
  valid: boolean;
  standard_errors: TelegramTemplateDiagnostic[];
  rich_errors: TelegramTemplateDiagnostic[];
  warnings: TelegramTemplateDiagnostic[];
  previews: TelegramStudioScenarioPreview[];
}

export const telegramIntegrationsApi = {
  validateTelegramTemplate: (payload: {
    event: string;
    preset?: string;
    standard_template: string;
    rich_html: string;
  }) =>
    req<TelegramTemplateValidationResult>('/api/telegram/template/validate', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  transpileTelegramTemplate: (payload: { event: string; standard_template: string }) =>
    req<{ rich_html: string }>('/api/telegram/template/transpile', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  testTelegramTemplate: (payload: {
    event: string;
    scenario: string;
    mode?: string;
    telegram: AppConfig['telegram'];
  }) =>
    req<{ message: string }>('/api/telegram/template/test', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
