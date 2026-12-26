import { isServiceAccount } from '../accounts/accountFilters';
import { CopyButton } from '../ui/CopyButton';
import { Checkbox } from '../ui/FormControls';
import { MetaTag, RowActionMenu } from '../ui/PrecisionPrimitives';
import { tableTdCls } from '../ui/styles';
import { AccountMobileCard } from './account-row/AccountMobileCard';
import { AccountCapabilitySummary, AccountHealthStatus } from './account-row/AccountRowParts';
import { buildAccountMenuItems, type AccountTableRowProps } from './account-row/accountRowHelpers';

export { AccountMobileCard };
export type { AccountTableRowProps };

export function AccountTableRow(props: AccountTableRowProps) {
  const { account, health, driveNamesById, saChecked, onToggleSa, onResetHealth, onEdit } = props;
  const isSa = isServiceAccount(account);
  const menuItems = buildAccountMenuItems({ ...props, isSa });

  return (
    <tr
      className={`group/row hover:bg-surface-subtle/55 transition-colors duration-100 ${
        saChecked ? 'sf-row-selected' : ''
      }`}
    >
      <td className={`${tableTdCls} !px-0 lg:!px-2 !py-0 lg:!py-1.5 text-center border-b-0`}>
        {isSa ? (
          <Checkbox
            aria-label={`选择 Service Account ${account.name}`}
            checked={saChecked}
            title="勾选此 SA 参与联动清理流"
            onChange={(e) => onToggleSa(account.id, e.target.checked)}
          />
        ) : (
          <span aria-hidden="true" className="text-[11px] text-ink-subtle select-none">
            —
          </span>
        )}
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex items-center gap-2">
          <span className="font-medium text-ink-primary">{account.name}</span>
          <MetaTag>{isSa ? 'SA' : 'OAuth'}</MetaTag>
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex items-center gap-1 min-w-0">
          <span className="font-mono text-xs text-ink-secondary truncate max-w-[300px]">
            {account.email || '-'}
          </span>
          {account.email && (
            <span className="lg:opacity-0 lg:group-hover/row:opacity-100 focus-within:opacity-100 transition-opacity duration-150">
              <CopyButton text={account.email} label={`复制 ${account.name} 邮箱`} />
            </span>
          )}
        </div>
        {isSa && account.sa_project_id && (
          <div className="font-mono text-[11px] text-ink-muted">{account.sa_project_id}</div>
        )}
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex flex-wrap items-center gap-1.5 text-xs text-ink-secondary">
          <AccountCapabilitySummary account={account} isSa={isSa} />
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="inline-flex items-center gap-1.5">
          <AccountHealthStatus
            account={account}
            health={health}
            driveNamesById={driveNamesById}
            onResetHealth={onResetHealth}
          />
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 text-center whitespace-nowrap`}>
        <div className="inline-flex items-center justify-center gap-1">
          <button
            type="button"
            aria-label={`编辑 ${account.name}`}
            onClick={() => onEdit(account)}
            className="lg:opacity-0 lg:group-hover/row:opacity-100 focus:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-ring inline-flex items-center h-7 px-2 rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-xs font-medium text-ink-secondary hover:text-ink-primary transition-[opacity,color,background-color,border-color] duration-150"
          >
            编辑
          </button>
          <RowActionMenu ariaLabel={`更多操作：${account.name}`} items={menuItems} />
        </div>
      </td>
    </tr>
  );
}
