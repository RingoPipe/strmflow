import type { EmbyServerConfig } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import type { EmbyPathMapping, EmbyServerWebhookUrl, EmbyWebhookUrlInfo } from './embyPluginTypes';

export const HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER = '<已隐藏，留空保持不变，点击重置生成新密钥>';

export const JELLYFIN_WEBHOOK_TEMPLATE = `{
  "NotificationType": "{{NotificationType}}",
  "Name": "{{Name}}",
  "ItemId": "{{ItemId}}",
  "ItemType": "{{ItemType}}",
  "Path": "{{Path}}",
  "ServerId": "{{ServerId}}",
  "ServerName": "{{ServerName}}",
  "SeriesName": "{{SeriesName}}",
  "SeriesId": "{{SeriesId}}",
  "SeasonNumber": "{{SeasonNumber}}",
  "EpisodeNumber": "{{EpisodeNumber}}",
  "Year": "{{Year}}"
}`;

export function generateRandomSecretHex(bytes = 16): string {
  const buf = new Uint8Array(bytes);
  crypto.getRandomValues(buf);
  return Array.from(buf, (b) => b.toString(16).padStart(2, '0')).join('');
}

export function createDefaultEmbyServer(
  existingCount: number,
  now: number = Date.now()
): EmbyServerConfig {
  return {
    id: `emby-${now}`,
    name: existingCount === 0 ? '主 Emby' : 'Emby 从节点',
    server_type: 'emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: '',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    sync_subtitles_via_strm_assistant: false,
    path_mappings: [],
  };
}

export function isValidHttpUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') && Boolean(parsed.hostname)
    );
  } catch {
    return false;
  }
}

export function sanitizeEmbyTimeDelay(raw: string | number): number {
  const n = typeof raw === 'number' ? raw : Number(raw);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return Math.min(3600, Math.floor(n));
}

export function validateEmbyServer(item: EmbyServerConfig, isEditing: boolean): string | null {
  if (!item.name.trim() || !item.host.trim() || (!isEditing && !item.api_key.trim())) {
    return isEditing ? '请填写名称与内网地址' : '请填写名称、内网地址与 API Key';
  }
  if (!isValidHttpUrl(item.host)) {
    return '内网地址需为有效的 http:// 或 https:// URL';
  }
  if (item.public_host.trim() && !isValidHttpUrl(item.public_host)) {
    return '公网地址需为有效的 http:// 或 https:// URL';
  }
  return null;
}

export function validateEmbyServerFields(
  item: EmbyServerConfig,
  isEditing: boolean
): Partial<Record<'name' | 'host' | 'public_host' | 'api_key', string>> {
  const errors: Partial<Record<'name' | 'host' | 'public_host' | 'api_key', string>> = {};
  if (!item.name.trim()) {
    errors.name = '请填写名称';
  }
  if (!item.host.trim()) {
    errors.host = '请填写内网地址';
  } else if (!isValidHttpUrl(item.host)) {
    errors.host = '请填写有效的 http:// 或 https:// 地址';
  }
  if (item.public_host.trim() && !isValidHttpUrl(item.public_host)) {
    errors.public_host = '请填写有效的 http:// 或 https:// 地址';
  }
  if (!isEditing && !item.api_key.trim()) {
    errors.api_key = '请填写 API Key';
  }
  return errors;
}

export function formatRefreshTriggers(
  srv: Pick<
    EmbyServerConfig,
    | 'refresh_on_strm'
    | 'refresh_on_metadata'
    | 'refresh_on_wash'
    | 'sync_subtitles_via_strm_assistant'
  >
): string {
  return [
    srv.refresh_on_strm && 'STRM',
    srv.refresh_on_metadata && '元数据',
    srv.refresh_on_wash && '洗版',
    srv.sync_subtitles_via_strm_assistant && '神医字幕',
  ]
    .filter(Boolean)
    .join(' / ');
}

export function buildEmbyWebhookUrl(
  publicUrl: string | undefined,
  origin: string,
  callbackSecret: string,
  serverId?: string
): EmbyWebhookUrlInfo {
  const originBase = (publicUrl?.trim() || origin).replace(/\/+$/, '');
  const baseUrl = `${originBase}/api/webhook/emby`;
  const jellyfinBaseUrl = `${originBase}/api/webhook/jellyfin`;
  const trimmedSecret = callbackSecret.trim();
  const hasVisibleSecret = trimmedSecret.length > 0;
  const trimmedServerId = serverId?.trim() ?? '';
  const serverSuffix = trimmedServerId ? `&server_id=${encodeURIComponent(trimmedServerId)}` : '';
  const tokenParam = hasVisibleSecret
    ? encodeURIComponent(trimmedSecret)
    : HIDDEN_WEBHOOK_TOKEN_PLACEHOLDER;
  const inboundUrl = `${baseUrl}?token=${tokenParam}${serverSuffix}`;
  const jellyfinInboundUrl = `${jellyfinBaseUrl}?token=${tokenParam}${serverSuffix}`;
  return { baseUrl, inboundUrl, jellyfinBaseUrl, jellyfinInboundUrl, hasVisibleSecret };
}

export function buildEmbyServerWebhookUrls(
  publicUrl: string | undefined,
  origin: string,
  callbackSecret: string,
  servers: Pick<EmbyServerConfig, 'id' | 'name' | 'enabled' | 'server_type'>[]
): EmbyServerWebhookUrl[] {
  const validServers = servers.filter((srv) => srv.id.trim().length > 0);
  if (validServers.length < 2) {
    return [];
  }
  return validServers.map((srv) => {
    const trimmedId = srv.id.trim();
    const urls = buildEmbyWebhookUrl(publicUrl, origin, callbackSecret, trimmedId);
    const isJellyfin = srv.server_type === 'jellyfin';
    return {
      serverId: trimmedId,
      serverName: srv.name.trim() || trimmedId,
      serverType: srv.server_type ?? 'emby',
      enabled: srv.enabled,
      inboundUrl: isJellyfin ? urls.jellyfinInboundUrl : urls.inboundUrl,
    };
  });
}

export function buildTaskPathMapping(
  tasks: SyncTask[],
  selectedTaskId: string,
  embyDir: string
): EmbyPathMapping | null {
  const task = tasks.find((x) => x.id === (selectedTaskId || tasks[0]?.id));
  if (!task) {
    return null;
  }
  return {
    from_prefix: task.strm_output_dir,
    to_prefix: embyDir.trim(),
  };
}

export function validateForceRefreshPath(path: string): string | null {
  return path.trim() ? null : '请填写刷新路径';
}
