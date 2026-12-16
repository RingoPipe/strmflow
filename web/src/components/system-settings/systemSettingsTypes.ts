import type { AppConfig, StrmDefaultsConfig, UpdateConfig } from '../../types';

export type SettingsSection =
  'auth' | 'network' | 'webhook' | 'defaults' | 'logging' | 'update' | 'backup';

export type SettingsNotifyFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export interface SystemSettingsPanelProps {
  config: AppConfig;
  onSaveConfig: (next: AppConfig, opts?: { restore?: boolean }) => Promise<void>;
  notify: SettingsNotifyFn;
}

export interface SettingsSectionItem {
  key: SettingsSection;
  label: string;
}

export const SETTINGS_SECTIONS: SettingsSectionItem[] = [
  { key: 'auth', label: '常规与访问鉴权' },
  { key: 'network', label: '网络代理与限流' },
  { key: 'webhook', label: 'Google Push 监听' },
  { key: 'defaults', label: '默认同步规则' },
  { key: 'logging', label: '日志文件策略' },
  { key: 'update', label: '版本与系统更新' },
  { key: 'backup', label: '配置备份与恢复' },
];

export const DEFAULT_UPDATE_CONFIG: UpdateConfig = {
  channel: 'auto',
  auto_check_enabled: true,
  check_interval_hours: 6,
  auto_update_enabled: false,
  notify_on_new_version: true,
  watchtower_url: '',
  watchtower_token: '',
  clear_watchtower_token: false,
};

export const DEFAULT_STRM_DEFS: StrmDefaultsConfig = {
  default_strm_output_root: './strm_output',
  default_strm_mode: 'cloud',
  default_cloud_link_type: 'cd2',
  default_cloud_base_url: 'http://127.0.0.1:19798',
  default_cloud_url_suffix: '',
  default_strm_exts: '.mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm',
  default_meta_exts: '.nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup',
  default_upload_whitelist: '.nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup',
  default_exclude_keywords: 'sample;预告;@eaDir',
  default_min_video_size_mb: 10,
  default_max_meta_size_mb: 100,
  default_oversized_meta_approval_enabled: true,
  default_circuit_breaker_enabled: true,
};
