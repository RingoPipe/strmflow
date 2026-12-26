import { useMemo } from 'react';
import type { AccountHealthSnapshot } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { Checkbox } from '../../ui/FormControls';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { btnGhostCls, tableThCls } from '../../ui/styles';
import { isServiceAccount } from '../../accounts/accountFilters';
import { AccountTableRow } from '../AccountTableRow';
import { findPersonalDrive } from '../accountListHelpers';
import type { AccountListState } from '../useAccountListState';
import type { AccountRowActionHandlers } from './useAccountListActions';

interface AccountsDesktopTableProps {
  totalAccounts: number;
  listState: AccountListState;
  healthMap: Map<string, AccountHealthSnapshot>;
  driveNamesById: Map<string, string>;
  drives: DriveRecord[];
  actions: AccountRowActionHandlers;
}

export function AccountsDesktopTable({
  totalAccounts,
  listState,
  healthMap,
  driveNamesById,
  drives,
  actions,
}: AccountsDesktopTableProps) {
  const selectedSaIdSet = useMemo(
    () => new Set(listState.selectedSaIds),
    [listState.selectedSaIds]
  );
  const somePagedSasChecked =
    listState.somePagedSasChecked ??
    (!listState.allPagedSasChecked && listState.pagedSaIds.some((id) => selectedSaIdSet.has(id)));

  return (
    <ScrollableTable label="已授权账号列表">
      <thead>
        <tr>
          <th
            scope="col"
            className={`${tableThCls} w-11 lg:w-10 !px-0 lg:!px-2 !py-0 lg:!py-1.5 text-center`}
          >
            <Checkbox
              ref={(el) => {
                if (el) el.indeterminate = somePagedSasChecked;
              }}
              aria-label="全选本页 SA 账号"
              aria-checked={somePagedSasChecked ? 'mixed' : undefined}
              disabled={listState.pagedSaIds.length === 0}
              checked={listState.allPagedSasChecked}
              title={
                listState.pagedSaIds.length > 0
                  ? '全选 / 取消本页 SA（用于联动清理流）'
                  : '本页无 SA 账号'
              }
              onChange={(e) => listState.toggleAllPagedSas(e.target.checked)}
            />
          </th>
          <th scope="col" className={tableThCls}>
            备注名称 / 类型
          </th>
          <th scope="col" className={tableThCls}>
            账号邮箱 / GCP 项目
          </th>
          <th scope="col" className={tableThCls}>
            权限与配额
          </th>
          <th scope="col" className={tableThCls}>
            调度状态
          </th>
          <th scope="col" className={`${tableThCls} text-center w-28`}>
            操作
          </th>
        </tr>
      </thead>
      <tbody className="sf-tbody">
        {listState.filteredAccounts.length === 0 ? (
          <tr>
            <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
              {totalAccounts === 0 ? (
                '暂无授权账号，点击右上角「添加 OAuth 账号」或切到「批量导入 SA」导入凭证'
              ) : (
                <div className="flex flex-col items-center gap-2">
                  <span>没有符合当前筛选条件的账号</span>
                  <button type="button" onClick={listState.resetFilters} className={btnGhostCls}>
                    重置筛选条件
                  </button>
                </div>
              )}
            </td>
          </tr>
        ) : (
          listState.pagedAccounts.map((acc) => {
            const isSa = isServiceAccount(acc);
            return (
              <AccountTableRow
                key={acc.id}
                account={acc}
                health={healthMap.get(acc.id)}
                driveNamesById={driveNamesById}
                personalDrive={isSa ? undefined : findPersonalDrive(drives, acc.id)}
                saChecked={isSa && selectedSaIdSet.has(acc.id)}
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
          })
        )}
      </tbody>
    </ScrollableTable>
  );
}
