import { CheckCircle2, Loader2, ShieldOff } from 'lucide-react';
import type { SaCleanupReport } from '../../../types/accounts';
import { btnDangerToolbarCls, btnSecondaryCls } from '../../ui/styles';
import type { SaCleanupBusyMode } from './types';

interface PoolCleanupActionsBarProps {
  busy: SaCleanupBusyMode;
  elapsedSec: number;
  report: SaCleanupReport | null;
  onPreview: () => Promise<void>;
  onConfirmExecute: () => Promise<void>;
}

export function PoolCleanupActionsBar({
  busy,
  elapsedSec,
  report,
  onPreview,
  onConfirmExecute,
}: PoolCleanupActionsBarProps) {
  return (
    <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
      <button
        type="button"
        disabled={Boolean(busy)}
        aria-busy={busy === 'preview' || undefined}
        onClick={() => void onPreview()}
        className={btnSecondaryCls}
      >
        {busy === 'preview' ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        ) : null}
        {busy === 'preview' ? `正在 Dry-Run 预览 (${elapsedSec}s)...` : '演练预览 (Dry-Run)'}
      </button>
      {report && !report.dry_run && report.errors.length === 0 ? (
        <span
          role="status"
          aria-live="polite"
          className="inline-flex items-center gap-1.5 h-9 rounded-lg border border-border-success bg-surface-success px-3 text-xs leading-none font-semibold text-ink-success tabular-nums"
        >
          <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
          本次清理已执行完毕 ({report.total_executed}/{report.total_matched})
        </span>
      ) : (
        <button
          type="button"
          disabled={Boolean(busy) || !report || !report.dry_run || report.total_matched === 0}
          aria-busy={busy === 'execute' || undefined}
          onClick={() => void onConfirmExecute()}
          className={btnDangerToolbarCls}
        >
          {busy === 'execute' ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          {busy === 'execute'
            ? `正在执行云端清理 (${elapsedSec}s)...`
            : `确认执行清理 (${report?.dry_run ? report.total_matched : 0})`}
        </button>
      )}
    </div>
  );
}
