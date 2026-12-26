import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types/accounts';

interface AuditSummaryCardsProps {
  audit: AccountAuditResp;
  hasDangling: boolean;
  cleanRes: CleanupInvalidAccountsResp | null;
}

export function AuditSummaryCards({ audit, hasDangling, cleanRes }: AuditSummaryCardsProps) {
  return (
    <>
      <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
        <div className="rounded-lg border border-border-default bg-surface-subtle/70 px-3 py-2">
          <div className="text-[11px] text-ink-muted">检测总数</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-ink-primary">
            {audit.total}
          </div>
        </div>
        <div className="rounded-lg border border-border-success bg-surface-success/70 px-3 py-2">
          <div className="text-[11px] text-emerald-700 dark:text-emerald-300">正常可用</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-emerald-700 dark:text-emerald-300">
            {audit.ok_count}
          </div>
        </div>
        <div className="rounded-lg border border-border-danger bg-surface-danger/70 px-3 py-2">
          <div className="text-[11px] text-red-700 dark:text-red-300">确定失效 (dead)</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-red-700 dark:text-red-300">
            {audit.dead_count}
          </div>
        </div>
        <div className="rounded-lg border border-border-warning bg-surface-warning/70 px-3 py-2">
          <div className="text-[11px] text-amber-700 dark:text-amber-300">无共享盘权限</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-amber-700 dark:text-amber-300">
            {audit.no_drive_count}
          </div>
        </div>
        <div className="rounded-lg border border-border-default bg-surface-card px-3 py-2">
          <div className="text-[11px] text-ink-muted">临时网络异常</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-ink-secondary">
            {audit.transient_count}
          </div>
        </div>
      </div>

      {hasDangling && (
        <div className="flex items-center gap-2 rounded-md border border-border-default bg-surface-subtle/70 px-3 py-2 text-ink-secondary">
          <AlertTriangle
            className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400"
            aria-hidden="true"
          />
          <span>
            检测到 <b>{audit.dangling_account_ids.length}</b> 条号池悬空账号引用（指向已被删除的账号
            ID），点击右下角清理按钮将一并自动修剪。
          </span>
        </div>
      )}

      {cleanRes && (
        <div
          role="status"
          aria-live="polite"
          className="flex flex-wrap items-center gap-2 rounded-md border border-border-default bg-surface-subtle/70 px-3 py-2 text-ink-secondary"
        >
          <CheckCircle2
            className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
          <span>
            上次清理完成：删除本地账号 <b>{cleanRes.deleted_count}</b>，移出号池{' '}
            <b>{cleanRes.removed_from_pool}</b>，修剪悬空引用 <b>{cleanRes.dangling_pruned}</b>
            {cleanRes.skipped_bound.length > 0 && (
              <span className="ml-2 text-amber-700 dark:text-amber-300">
                （已跳过 {cleanRes.skipped_bound.length} 个正在充当网盘主账号的受保护记录）
              </span>
            )}
          </span>
        </div>
      )}
    </>
  );
}
