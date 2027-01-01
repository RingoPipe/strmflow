import type { CircuitBreakerMeta, PendingApprovalBatch } from '../../../types/tasks';

export interface BreakerDisplay {
  badge: string;
  metrics: string[];
}

export interface PendingDeletePathsSummary {
  folderCount: number;
  fileCount: number;
  allPaths: string[];
}

export function formatByteSize(bytes: number): string {
  const safe = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  const mb = safe / (1024 * 1024);
  if (mb >= 1024) {
    return `${(mb / 1024).toFixed(2)} GB`;
  }
  if (mb >= 1) {
    return `${mb.toFixed(1)} MB`;
  }
  const kb = safe / 1024;
  return kb >= 1 ? `${kb.toFixed(0)} KB` : `${safe} B`;
}

export function formatBreakerDisplay(meta: CircuitBreakerMeta): BreakerDisplay | null {
  if (meta.rule !== 'count' && meta.rule !== 'ratio' && meta.rule !== 'wipeout') {
    return null;
  }
  const effective = meta.current_net_deletes + meta.recent_net_deletes;
  const hasWindow = meta.recent_net_deletes > 0 && meta.window_minutes > 0;
  const badge =
    meta.rule === 'wipeout'
      ? '清空保护'
      : meta.rule === 'ratio'
        ? hasWindow
          ? `${meta.window_minutes}m 比例超限`
          : '比例超限'
        : hasWindow
          ? `${meta.window_minutes}m 窗口超限`
          : '数量超限';

  if (meta.rule === 'wipeout') {
    const metrics = [
      hasWindow
        ? `${meta.window_minutes}m 累计 ${effective} / ${meta.total_existing_strms}`
        : `拟清空 ${effective} / ${meta.total_existing_strms}`,
    ];
    if (hasWindow) {
      metrics.push(`本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`);
    }
    return { badge, metrics };
  }

  if (meta.rule === 'ratio') {
    if (meta.total_existing_strms <= 0) {
      return null;
    }
    const pct = ((effective / meta.total_existing_strms) * 100).toFixed(1);
    const limitPct = Math.round(meta.threshold_ratio * 100);
    const primary = hasWindow
      ? `${meta.window_minutes}m 累计 ${effective} / ${meta.total_existing_strms} (${pct}% > ${limitPct}%)`
      : `净删 ${effective} / ${meta.total_existing_strms} (${pct}% > ${limitPct}%)`;
    const metrics = hasWindow
      ? [primary, `本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`]
      : [primary];
    return { badge, metrics };
  }

  const primary = hasWindow
    ? `${meta.window_minutes}m 累计 ${effective} / ${meta.threshold_count}`
    : `净删 ${effective} / ${meta.threshold_count}`;
  const metrics = hasWindow
    ? [primary, `本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`]
    : [primary];
  return { badge, metrics };
}

export function formatPendingPathsSummary(folderCount: number, fileCount: number): string {
  if (folderCount > 0 && fileCount > 0) {
    return `本次待删路径 (${folderCount} 目录 · ${fileCount} 文件)`;
  }
  if (folderCount > 0) {
    return `本次待删路径 (${folderCount} 目录)`;
  }
  return `本次待删路径 (${fileCount})`;
}

export function buildPendingDeletePaths(batch: PendingApprovalBatch): PendingDeletePathsSummary {
  const folderPaths = Array.isArray(batch.delete_folder_paths) ? batch.delete_folder_paths : [];
  const strmPaths = Array.isArray(batch.delete_strm_paths) ? batch.delete_strm_paths : [];
  const metaPaths = Array.isArray(batch.delete_meta_paths) ? batch.delete_meta_paths : [];
  const folderCount = folderPaths.length;
  const fileCount = strmPaths.length + metaPaths.length;
  const allPaths = [
    ...folderPaths.map((p) => `[目录] ${p}`),
    ...strmPaths.map((p) => `[STRM] ${p}`),
    ...metaPaths.map((p) => `[元数据] ${p}`),
  ];
  return { folderCount, fileCount, allPaths };
}

export function isEmbyWebhookBatch(batch: PendingApprovalBatch): boolean {
  return (
    batch.breaker_meta?.source === 'emby_webhook' || (batch.reason ?? '').startsWith('Emby Webhook')
  );
}

export function getApprovalsModalTitle(
  count: number,
  hasOversized: boolean,
  hasDelete: boolean
): string {
  if (hasOversized && hasDelete) {
    return `待办审批 (${count})`;
  }
  if (hasOversized) {
    return `超大元数据待办 (${count})`;
  }
  return `防炸库熔断 · 待确认删除 (${count})`;
}
