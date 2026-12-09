import type { AppConfig } from '../../types';

export type NotifyTab = 'telegram' | 'wechat' | 'custom' | 'webhook';

export type NotifyChannel = 'telegram' | 'wechat' | 'custom';

export type NotifyToastFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export type TelegramConfig = AppConfig['telegram'];
export type WeChatConfig = AppConfig['wechat'];
export type CustomNotifyConfig = AppConfig['custom_notify'];

export interface NotifyPipelinesPanelProps {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: NotifyToastFn;
}
