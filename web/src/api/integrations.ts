import { embyIntegrationsApi } from './integrations/emby';
import { moviePilotIntegrationsApi } from './integrations/moviepilot';
import { pipelineIntegrationsApi } from './integrations/pipelines';
import { storageIntegrationsApi } from './integrations/storage';
import { telegramIntegrationsApi } from './integrations/telegram';

export type {
  CloudMetaSyncPolicy,
  EmbyForceRefreshInspectResp,
  EmbyForceRefreshMatchedTask,
  EmbyManualRefreshMode,
} from './integrations/emby';
export type {
  TelegramStudioScenarioPreview,
  TelegramTemplateDiagnostic,
  TelegramTemplateValidationResult,
} from './integrations/telegram';

export const integrationsApi = {
  ...embyIntegrationsApi,
  ...moviePilotIntegrationsApi,
  ...storageIntegrationsApi,
  ...pipelineIntegrationsApi,
  ...telegramIntegrationsApi,
};
