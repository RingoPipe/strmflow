import { Loader2, RefreshCw, Trash2 } from 'lucide-react';
import type { AccountAuditResp } from '../../../types/accounts';
import { btnDangerToolbarCls, btnSecondaryCls } from '../../ui/styles';
import type { AuditCleanupMode } from './auditHelpers';

interface AuditModalFooterProps {
  audit: AccountAuditResp | null;
  selectedCount: number;
  hasDangling: boolean;
  loading: boolean;
  cleaning: boolean;
  canExecute: boolean;
  cleanupMode: AuditCleanupMode;
  onRerunAudit: () => void;
  onClose: () => void;
  onExecuteCleanup: () => void;
}

export function AuditModalFooter({
  audit,
  selectedCount,
  hasDangling,
  loading,
  cleaning,
  canExecute,
  cleanupMode,
  onRerunAudit,
  onClose,
  onExecuteCleanup,
}: AuditModalFooterProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 w-full">
      <div className="text-xs text-ink-muted tabular-nums">
        {audit && (
          <>
            已勾选 <b className="text-ink-primary">{selectedCount}</b> 个账号
            {hasDangling && (
              <span className="ml-2 text-ink-warning">
                + {audit.dangling_account_ids.length} 条悬空池引用将自动修剪
              </span>
            )}
          </>
        )}
      </div>
      <div className="inline-flex items-center gap-2">
        <button
          type="button"
          disabled={loading || cleaning}
          aria-busy={loading || undefined}
          onClick={onRerunAudit}
          className={btnSecondaryCls}
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`}
            aria-hidden="true"
          />
          重新检测
        </button>
        <button type="button" disabled={cleaning} onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
        <button
          type="button"
          disabled={!canExecute}
          aria-busy={cleaning || undefined}
          onClick={onExecuteCleanup}
          className={btnDangerToolbarCls}
        >
          {cleaning ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          {cleaning
            ? '清理中...'
            : cleanupMode === 'remove_from_pool'
              ? `移出号池 (${selectedCount})`
              : `清理所选账号 (${selectedCount})`}
        </button>
      </div>
    </div>
  );
}
