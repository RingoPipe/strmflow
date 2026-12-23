import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import { CopyButton } from '../../ui/CopyButton';

interface DirectSaTargetSummaryProps {
  selectedSas: GoogleAccount[];
  affectedPools: AccountPool[];
  saEmailsText: string;
}

export function DirectSaTargetSummary({
  selectedSas,
  affectedPools,
  saEmailsText,
}: DirectSaTargetSummaryProps) {
  return (
    <div className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-1.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="font-semibold text-slate-800 dark:text-zinc-100">
          待清理目标：{selectedSas.length} 个 Service Account
          {affectedPools.length > 0 && (
            <span className="ml-2 font-normal text-ink-muted">
              （将同步从号池「{affectedPools.map((p) => p.name).join('、')}」自动移出）
            </span>
          )}
        </div>
        {saEmailsText && <CopyButton text={saEmailsText} label="复制邮箱清单" />}
      </div>
      <div className="flex flex-wrap gap-1.5 max-h-20 overflow-y-auto">
        {selectedSas.map((sa) => (
          <span
            key={sa.id}
            className="rounded border border-border-default bg-surface-card px-2 py-0.5 font-mono text-[11px] text-ink-secondary"
          >
            {sa.name}
          </span>
        ))}
      </div>
    </div>
  );
}
