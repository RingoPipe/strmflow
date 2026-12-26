import type { AppConfig } from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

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
  validateTelegramTemplate: (
    payload: {
      event: string;
      preset?: string;
      standard_template: string;
      rich_html: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<TelegramTemplateValidationResult>('/api/telegram/template/validate', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  transpileTelegramTemplate: (
    payload: { event: string; standard_template: string },
    opts?: ApiRequestOptions
  ) =>
    req<{ rich_html: string }>('/api/telegram/template/transpile', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  testTelegramTemplate: (
    payload: {
      event: string;
      scenario: string;
      mode?: string;
      telegram: AppConfig['telegram'];
    },
    opts?: ApiRequestOptions
  ) =>
    req<{ message: string }>('/api/telegram/template/test', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
};
