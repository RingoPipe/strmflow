import type { AppConfig } from '../../types/config';

export type NotifyTab = 'telegram' | 'wechat' | 'custom' | 'webhook';

export type NotifyChannel = 'telegram' | 'wechat' | 'custom';

export type TelegramConfig = AppConfig['telegram'];
export type WeChatConfig = AppConfig['wechat'];
export type CustomNotifyConfig = AppConfig['custom_notify'];
