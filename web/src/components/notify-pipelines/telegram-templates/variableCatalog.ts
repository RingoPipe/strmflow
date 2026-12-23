import { CIRCUIT_BREAKER_VARIABLES } from './circuitBreakerVariables';
import { EMBY_EVENT_VARIABLES } from './embyVariables';
import { SYNC_COMMON_VARIABLES } from './syncVariables';
import type { TelegramTemplateEventKey, TelegramVariableSpec } from './templateEngine';

export const TELEGRAM_EVENT_VARIABLES: Record<TelegramTemplateEventKey, TelegramVariableSpec[]> = {
  realtime_strm: SYNC_COMMON_VARIABLES,
  sync_task: SYNC_COMMON_VARIABLES,
  emby_event: EMBY_EVENT_VARIABLES,
  circuit_breaker: CIRCUIT_BREAKER_VARIABLES,
};
