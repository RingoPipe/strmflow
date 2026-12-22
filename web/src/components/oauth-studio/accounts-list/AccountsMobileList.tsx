import type { AccountHealthSnapshot } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { Checkbox } from '../../ui/FormControls';
import { btnGhostCls } from '../../ui/styles';
import { isServiceAccount } from '../../accounts/accountFilters';
import { AccountMobileCard } from '../AccountTableRow';
import { findPersonalDrive } from '../accountListHelpers';
import type { AccountListState } from '../useAccountListState';
import type { AccountRowActionHandlers } from './useAccountListActions';

interface AccountsMobileListProps {
  totalAccounts: number;
  listState: AccountListState;
  healthMap: Map<string, AccountHealthSnapshot>;
  driveNamesById: Map<string, string>;
  drives: DriveRecord[];
  actions: AccountRowActionHandlers;
}

export function AccountsMobileList({
  totalAccounts,
  listState,
  healthMap,
  driveNamesById,
  drives,
  actions,
}: AccountsMobileListProps) {
  return (
    <div>
      {listState.pagedSaIds.length > 0 && (
        <div className="flex items-center justify-between px-3.5 py-2 border-b border-border-subtle bg-surface-subtle/50 text-xs text-ink-secondary">
          <Checkbox
            aria-label="全选本页 SA 账号"
            checked={listState.allPagedSasChecked}
            onChange={(e) => listState.toggleAllPagedSas(e.target.checked)}
            label={<span className="ml-2">全选本页 SA ({listState.pagedSaIds.length})</span>}
            wrapperClassName="-ml-2"
          />
        </div>
      )}
      {listState.filteredAccounts.length === 0 ? (
        <div className="py-10 px-4 text-center text-xs text-ink-muted">
          {totalAccounts === 0 ? (
            '暂无授权账号，点击上方「添加 OAuth 账号」或切到「批量导入 SA」导入凭证'
          ) : (
            <div className="flex flex-col items-center gap-2">
              <span>没有符合当前筛选条件的账号</span>
              <button type="button" onClick={listState.resetFilters} className={btnGhostCls}>
                重置筛选条件
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="divide-y divide-border-subtle">
          {listState.pagedAccounts.map((acc) => {
            const isSa = isServiceAccount(acc);
            return (
              <AccountMobileCard
                key={acc.id}
                account={acc}
                health={healthMap.get(acc.id)}
                driveNamesById={driveNamesById}
                personalDrive={isSa ? undefined : findPersonalDrive(drives, acc.id)}
                saChecked={isSa && listState.selectedSaIds.includes(acc.id)}
                isScanning={actions.busyAccountId === acc.id}
                onToggleSa={listState.toggleSaSelection}
                onResetHealth={actions.onResetHealth}
                onScanDrives={actions.onScanDrives}
                onRemovePersonalDrive={actions.onRemovePersonalDrive}
                onAddPersonalDrive={actions.onAddPersonalDrive}
                onEdit={actions.onEdit}
                onDirectCleanup={actions.onDirectCleanup}
                onDelete={actions.onDelete}
              />
            );
          })}
        </div>
      )}
    </div>
  );
}
