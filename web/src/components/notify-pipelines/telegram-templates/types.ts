export type TelegramTemplateEventKey =
  'realtime_strm' | 'sync_task' | 'emby_event' | 'circuit_breaker';

export type TelegramRenderMode = 'rich' | 'standard';

export interface TelegramVariableSpec {
  label: string;
  token: string;
  desc: string;
  sample: string;
  group: string;
  rawHtml?: boolean;
}

export interface TelegramScenarioMeta {
  key: string;
  label: string;
  hasPoster?: boolean;
  hasButtons?: boolean;
}

export interface TelegramScenarioSpec extends TelegramScenarioMeta {
  sampleVars: Record<string, string>;
}

export interface PreviewInlineButton {
  text: string;
  url: string;
  style?: string;
}
