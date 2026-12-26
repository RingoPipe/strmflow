import type { AlistTarget, CloudStatusRule, RcloneTarget } from '../../types/config';
import type { SyncTask } from '../../types/tasks';

export type StorageTabKey = 'rclone' | 'shared_regex' | 'alist' | 'mount';

export const DEFAULT_RCLONE_ENDPOINT = '/vfs/refresh';
export const RCLONE_ENDPOINTS = ['/vfs/refresh', '/rc/vfs/refresh'] as const;

export function createDefaultRcloneTarget(now: number = Date.now()): RcloneTarget {
  return {
    id: `rc-${now}`,
    name: 'Rclone 挂载',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: DEFAULT_RCLONE_ENDPOINT,
    username: '',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [],
    regex_mappings: [],
  };
}

export function createDefaultAlistTarget(now: number = Date.now()): AlistTarget {
  return {
    id: `al-${now}`,
    name: 'Alist 服务',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: '',
    timeout_seconds: 60,
    mappings: [],
    regex_mappings: [],
  };
}

export function createDefaultMountCheck(now: number = Date.now()): CloudStatusRule {
  return {
    id: `mnt-${now}`,
    name: '默认挂载检测',
    enabled: true,
    sign_file: '',
    sign_file_url: '',
  };
}

export function countRcloneRules(
  target: Pick<RcloneTarget, 'mappings'> & { regex_mappings?: RcloneTarget['regex_mappings'] }
): number {
  return target.mappings.length + (target.regex_mappings?.length || 0);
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

export function parseTimeoutSeconds(raw: string, fallback = 60): number {
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return fallback;
  return Math.max(1, Math.min(600, Math.floor(n)));
}

export function toggleItemEnabledAt<T extends { enabled: boolean }>(
  items: T[],
  idx: number,
  enabled: boolean
): T[] {
  return items.map((item, i) => (i === idx ? { ...item, enabled } : item));
}

export function removeItemAt<T>(items: T[], idx: number): T[] {
  return items.filter((_, i) => i !== idx);
}

export function getRclonePasswordTip(isEditing: boolean): string {
  return isEditing
    ? '已保存的密码不会回显，留空保存将保留原值；如需移除 Basic Auth 密码请点击右侧清除按钮'
    : '可选，用于 Rclone RC Basic Auth 鉴权';
}

export function getRclonePasswordPlaceholder(isEditing: boolean, clearPassword?: boolean): string {
  if (clearPassword) return '保存后将清除已保存密码';
  return isEditing ? '留空保持不变' : '可选';
}

export function getAlistTokenTip(isEditing: boolean): string | undefined {
  return isEditing ? '已保存的 Token 不会回显，留空保存将保留原值' : undefined;
}

export function getAlistTokenPlaceholder(isEditing: boolean): string {
  return isEditing ? '留空保持不变' : '';
}

export function getBoundMountTaskNames(tasks: SyncTask[], ruleId: string): string[] {
  const trimmedId = ruleId.trim();
  if (!trimmedId) return [];
  return tasks
    .filter((task) => (task.mount_check_group_id || '').trim() === trimmedId)
    .map((task) => task.name.trim() || task.id);
}
