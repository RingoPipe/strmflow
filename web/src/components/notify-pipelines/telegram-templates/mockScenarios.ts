import { CIRCUIT_BREAKER_SCENARIOS } from './circuitBreakerMockScenarios';
import { EMBY_EVENT_SCENARIOS } from './embyMockScenarios';
import { REALTIME_STRM_SCENARIOS, SYNC_TASK_SCENARIOS } from './syncMockScenarios';
import type { TelegramScenarioSpec, TelegramTemplateEventKey } from './templateEngine';

export const TELEGRAM_EVENT_SCENARIOS: Record<TelegramTemplateEventKey, TelegramScenarioSpec[]> = {
  realtime_strm: REALTIME_STRM_SCENARIOS,
  sync_task: SYNC_TASK_SCENARIOS,
  emby_event: EMBY_EVENT_SCENARIOS,
  circuit_breaker: CIRCUIT_BREAKER_SCENARIOS,
};
