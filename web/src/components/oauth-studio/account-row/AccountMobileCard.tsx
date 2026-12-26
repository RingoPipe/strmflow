import { isServiceAccount } from '../../accounts/accountFilters';
import { CopyButton } from '../../ui/CopyButton';
import { Checkbox } from '../../ui/FormControls';
import { MetaTag, RowActionMenu } from '../../ui/PrecisionPrimitives';
import { buildAccountMenuItems, type AccountTableRowProps } from './accountRowHelpers';
import { AccountCapabilitySummary, AccountHealthStatus } from './AccountRowParts';

export function AccountMobileCard(props: AccountTableRowProps) {
  const { account, health, driveNamesById, saChecked, onToggleSa, onResetHealth, onEdit } = props;
  const isSa = isServiceAccount(account);
  const menuItems = buildAccountMenuItems({ ...props, isSa });

  return (
    <div
      className={`p-3.5 space-y-2.5 transition-colors ${saChecked ? 'sf-row-selected' : ''}`}
      data-testid={`account-mobile-card-${account.id}`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          {isSa && (
            <Checkbox
              aria-label={`选择 Service Account ${account.name}`}
              checked={saChecked}
              onChange={(e) => onToggleSa(account.id, e.target.checked)}
              wrapperClassName="-ml-2"
            />
          )}
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="font-medium text-sm text-ink-primary break-words">
                {account.name}
              </span>
              <MetaTag>{isSa ? 'SA' : 'OAuth'}</MetaTag>
            </div>
            <div className="mt-1 flex items-center gap-1.5 min-w-0">
              <span className="font-mono text-xs text-ink-secondary break-all">
                {account.email || '-'}
              </span>
              {account.email && (
                <CopyButton text={account.email} label={`复制 ${account.name} 邮箱`} />
              )}
            </div>
            {isSa && account.sa_project_id && (
              <div className="font-mono text-[11px] text-ink-muted break-all">
                {account.sa_project_id}
              </div>
            )}
          </div>
        </div>
        <div className="shrink-0">
          <RowActionMenu ariaLabel={`更多操作：${account.name}`} items={menuItems} />
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
        <div className="flex flex-wrap items-center gap-1.5 text-xs text-ink-secondary">
          <AccountHealthStatus
            account={account}
            health={health}
            driveNamesById={driveNamesById}
            onResetHealth={onResetHealth}
          />
          <AccountCapabilitySummary account={account} isSa={isSa} />
        </div>
        <button
          type="button"
          aria-label={`编辑 ${account.name}`}
          onClick={() => onEdit(account)}
          className="inline-flex items-center justify-center min-h-[44px] px-3 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-ring text-xs font-medium text-ink-secondary hover:text-ink-primary"
        >
          编辑
        </button>
      </div>
    </div>
  );
}
