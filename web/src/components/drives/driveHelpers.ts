import type { DriveDedupeOptions, OpenListSourceConfig } from '../../types/drives';
import {
  computeJobElapsedSec,
  formatBytes as formatBytesBase,
  formatElapsed,
  formatEpoch,
} from '../../utils/format';

export const OPENLIST_QPS_MIN = 0.1;
export const OPENLIST_QPS_MAX = 20;

export function toSafeNonNegativeInt(value: unknown, fallback = 0): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.max(0, Math.floor(value));
}

export function clampOpenListQps(value: unknown, fallback = 1): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.min(OPENLIST_QPS_MAX, Math.max(OPENLIST_QPS_MIN, value));
}

export function validateOpenListHost(rawHost: string): string | undefined {
  const host = rawHost.trim();
  if (!host) {
    return '请填写 OpenList 服务地址';
  }
  if (!/^https?:\/\//i.test(host)) {
    return '服务地址需以 http:// 或 https:// 开头';
  }
  try {
    const parsed = new URL(host);
    if ((parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || !parsed.hostname) {
      return '请输入有效的 OpenList 服务地址（如 http://127.0.0.1:5244）';
    }
  } catch {
    return '请输入有效的 OpenList 服务地址（如 http://127.0.0.1:5244）';
  }
  return undefined;
}

export function sanitizeOpenListConfig(config: OpenListSourceConfig): OpenListSourceConfig {
  const trimmedRoot = (config.root_path || '').trim();
  const normalizedRoot = trimmedRoot
    ? trimmedRoot.startsWith('/')
      ? trimmedRoot
      : `/${trimmedRoot}`
    : '/';
  return {
    ...config,
    host: (config.host || '').trim(),
    root_path: normalizedRoot,
    qps_limit: clampOpenListQps(config.qps_limit, 1),
  };
}

export function buildChildCloudPath(currentPath: string, itemName: string): string {
  const safeBase = (currentPath || '/').replace(/\/+$/, '');
  const safeName = (itemName || '').replace(/^\/+/, '');
  return safeBase === '' ? `/${safeName}` : `${safeBase}/${safeName}`;
}

export function formatBytes(bytes: number): string {
  return formatBytesBase(Number.isFinite(bytes) && bytes >= 0 ? bytes : 0, { style: 'fixed2' });
}

export { formatEpoch, formatElapsed };
export { computeJobElapsedSec as jobElapsedSec };

export const DEFAULT_DEDUPE_OPTS: DriveDedupeOptions = {
  dry_run: true,
  path_prefix: '',
  merge_duplicate_dirs: true,
  dedupe_identical_files: true,
  size_mismatch_policy: 'smart_by_type',
  clean_zero_byte_files: true,
  clean_empty_dirs: true,
  write_pool_id: '',
  concurrency: 0,
};
