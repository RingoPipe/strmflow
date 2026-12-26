export interface TelegramTopicRouting {
  chat_id?: string;
  message_thread_id?: number | null;
  disable_notification?: boolean | null;
}

export type TelegramInlineButtonStyle = '' | 'primary' | 'success' | 'danger';

export interface TelegramInlineButtonTemplate {
  text: string;
  url: string;
  style?: TelegramInlineButtonStyle | string;
}

export interface TelegramSavedTemplate {
  id: string;
  name: string;
  event: string;
  standard_template: string;
  rich_html: string;
  inline_buttons?: TelegramInlineButtonTemplate[][] | null;
}

export interface TelegramChannelConfig {
  enabled: boolean;
  bot_token: string;
  chat_id: string;
  user_whitelist: string;
  use_google_proxy: boolean;
  notify_realtime_strm: boolean;
  notify_sync_task: boolean;
  notify_circuit_breaker: boolean;
  notify_emby_event: boolean;
  notify_system_health?: boolean;
  filter_words: string;
  api_base_url?: string;
  message_thread_id?: number | null;
  disable_notification?: boolean;
  protect_content?: boolean;
  enable_inline_buttons?: boolean;
  parse_mode?: 'rich' | 'standard' | 'html' | 'markdown' | string;
  template_preset?: 'compact' | 'detailed' | 'minimal' | 'emby_card' | string;
  emby_poster_style?: 'backdrop' | 'poster' | string;
  tmdb_api_key?: string;
  clear_tmdb_api_key?: boolean;
  custom_templates?: Record<string, string>;
  custom_rich_templates?: Record<string, string>;
  custom_inline_buttons?: Record<string, TelegramInlineButtonTemplate[][]>;
  saved_templates?: TelegramSavedTemplate[];
  active_template_ids?: Record<string, string>;
  emby_aggregate_window_secs?: number;
  category_routes?: Record<string, TelegramTopicRouting>;
}

export interface WeChatChannelConfig {
  enabled: boolean;
  mode: 'app' | 'webhook_bot' | string;
  corpid: string;
  appsecret: string;
  agentid: string;
  touser: string;
  proxy_url: string;
  bot_webhook_key: string;
  notify_realtime_strm: boolean;
  notify_sync_task: boolean;
  notify_circuit_breaker: boolean;
  notify_emby_event: boolean;
  notify_system_health?: boolean;
  filter_words: string;
  msg_type?: 'auto' | 'markdown' | 'news' | 'text' | string;
  default_pic_url?: string;
  default_link_url?: string;
}

export interface CustomMessageNotifyConfig {
  enabled: boolean;
  name: string;
  method: string;
  url: string;
  headers: Record<string, string>;
  body_template: string;
  notify_realtime_strm?: boolean;
  notify_sync_task?: boolean;
  notify_circuit_breaker?: boolean;
  notify_emby_event?: boolean;
  notify_system_health?: boolean;
}
