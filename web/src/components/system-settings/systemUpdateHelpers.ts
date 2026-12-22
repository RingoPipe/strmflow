import type { UpdateCapability, UpdateStatusSnapshot } from '../../types/config';

export const RESTART_POLL_INTERVAL_MS = 2000;
export const RESTART_POLL_MAX_ATTEMPTS = 45;

export const CAPABILITY_LABEL: Record<UpdateCapability, string> = {
  docker_socket: 'Docker Socket 热切换就绪（支持失败自动回滚）',
  watchtower_api: 'Watchtower API 更新就绪',
  docker_manual: 'Docker 仅检测提醒（未挂载 docker.sock）',
  native_binary: '裸机二进制自更新就绪（SHA-256 校验）',
};

export function clampCheckIntervalHours(rawValue: string): number {
  return Math.max(1, Math.min(168, Number(rawValue) || 6));
}

export function parseHealthzBootId(data: unknown): string | null {
  if (!data || typeof data !== 'object') return null;
  const bootId = (data as { boot_id?: unknown }).boot_id;
  if (typeof bootId === 'string' && bootId.trim()) {
    return bootId.trim();
  }
  return null;
}

export function formatCapabilityLabel(
  loading: boolean,
  status: UpdateStatusSnapshot | null
): string {
  if (loading && !status) {
    return '正在探测当前部署模式...';
  }
  return status ? CAPABILITY_LABEL[status.capability] : '未能获取更新能力状态';
}

export function formatApplyButtonLabel(params: {
  restarting: boolean;
  applying: boolean;
  latestVersion?: string;
}): string {
  if (params.restarting) return '正在重启恢复...';
  if (params.applying) return '更新执行中...';
  return `立即更新${params.latestVersion ? ` (${params.latestVersion})` : ''}`;
}
