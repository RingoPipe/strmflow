import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types';

interface AuditSummaryCardsProps {
  audit: AccountAuditResp;
  hasDangling: boolean;
  cleanRes: CleanupInvalidAccountsResp | null;
}

export function AuditSummaryCards({ audit, hasDangling, cleanRes }: AuditSummaryCardsProps) {
  return (
    <>
      <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2">
          <div className="text-[11px] text-ink-muted">检测总数</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-slate-800 dark:text-zinc-100">
            {audit.total}
          </div>
        </div>
        <div className="rounded-lg border border-emerald-200/70 dark:border-emerald-900/60 bg-emerald-50/60 dark:bg-emerald-950/30 px-3 py-2">
          <div className="text-[11px] text-emerald-700 dark:text-emerald-300">正常可用</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-emerald-700 dark:text-emerald-300">
            {audit.ok_count}
          </div>
        </div>
        <div className="rounded-lg border border-red-200/70 dark:border-red-900/60 bg-red-50/60 dark:bg-red-950/30 px-3 py-2">
          <div className="text-[11px] text-red-700 dark:text-red-300">确定失效 (dead)</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-red-700 dark:text-red-300">
            {audit.dead_count}
          </div>
        </div>
        <div className="rounded-lg border border-amber-200/70 dark:border-amber-900/60 bg-amber-50/60 dark:bg-amber-950/30 px-3 py-2">
          <div className="text-[11px] text-amber-700 dark:text-amber-300">无共享盘权限</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-amber-700 dark:text-amber-300">
            {audit.no_drive_count}
          </div>
        </div>
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
          <div className="text-[11px] text-ink-muted">临时网络异常</div>
          <div className="mt-0.5 text-lg font-semibold tabular-nums text-slate-700 dark:text-zinc-200">
            {audit.transient_count}
          </div>
        </div>
      </div>

      {hasDangling && (
        <div className="flex items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-slate-700 dark:text-zinc-200">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
          <span>
            检测到 <b>{audit.dangling_account_ids.length}</b> 条号池悬空账号引用（指向已被删除的账号
            ID），点击右下角清理按钮将一并自动修剪。
          </span>
        </div>
      )}

      {cleanRes && (
        <div className="flex flex-wrap items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-slate-700 dark:text-zinc-200">
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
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
