import { useCallback, useMemo, useState } from 'react';
import { Plus, ShieldOff } from 'lucide-react';
import type {
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
} from '../../types';
import { accountsApi } from '../../api/accounts';
import { drivesApi } from '../../api/drives';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  Checkbox,
  Panel,
  ScrollableTable,
  Toolbar,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  tableThCls,
  useConfirm,
} from '../UiPrimitives';
import { isServiceAccount } from '../accounts/accountFilters';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import { AccountListFilters } from './AccountListFilters';
import { AccountListPagination } from './AccountListPagination';
import { AccountTableRow } from './AccountTableRow';
import { SelectedSaBatchBar } from './SelectedSaBatchBar';
import { buildHealthMap, findPersonalDrive } from './accountListHelpers';
import type { NotifyFn } from './types';
import type { AccountListState } from './useAccountListState';

interface AccountsListTabProps {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  drives: DriveRecord[];
  listState: AccountListState;
  onOpenAddModal: () => void;
  onOpenAuditModal: () => void;
  onEditAccount: (account: GoogleAccount) => void;
  onOpenDirectCleanup: (targets: GoogleAccount[]) => void;
  onDiscoveredDrives: (data: DiscoveredDrivesData) => void;
  onRefreshAll: () => Promise<void>;
  notify: NotifyFn;
}

export function AccountsListTab({
  config,
  accounts,
  pools,
  accountHealth,
  drives,
  listState,
  onOpenAddModal,
  onOpenAuditModal,
  onEditAccount,
  onOpenDirectCleanup,
  onDiscoveredDrives,
  onRefreshAll,
  notify,
}: AccountsListTabProps) {
  const confirmDialog = useConfirm();
  const [busyAccountId, setBusyAccountId] = useState('');

  const healthMap = useMemo(() => buildHealthMap(accountHealth), [accountHealth]);

  const handleScanDrives = useCallback(
    async (accId: string) => {
      setBusyAccountId(accId);
      try {
        const res = await accountsApi.discoverDrives(accId);
        onDiscoveredDrives({
          accountId: accId,
          email: res.email,
          shared_drives: res.shared_drives,
        });
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      } finally {
        setBusyAccountId('');
      }
    },
    [notify, onDiscoveredDrives]
  );

  const handleResetHealth = useCallback(
    async (acc: GoogleAccount) => {
      await runMutation(async () => {
        await accountsApi.resetAccountHealth(acc.id);
        notify('info', `已重置「${acc.name}」的调度状态`);
        await onRefreshAll();
      }, notify);
    },
    [notify, onRefreshAll]
  );

  const handleRemovePersonalDrive = useCallback(
    async (personalDrive: DriveRecord) => {
      if (
        !(await confirmDialog({
          title: '移除个人盘',
          message: `确认取消添加个人盘「${personalDrive.drive_name}」？（将从网盘列表移除其本地索引）`,
          confirmLabel: '确认移除',
        }))
      ) {
        return;
      }
      try {
        await drivesApi.deleteDrive(personalDrive.drive_id);
        notify('info', '已取消添加个人云端硬盘');
        await onRefreshAll();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [confirmDialog, notify, onRefreshAll]
  );

  const handleAddPersonalDrive = useCallback(
    async (accountId: string) => {
      try {
        await drivesApi.saveDrive({
          drive_id: 'root',
          account_id: accountId,
          drive_name: config.google.personal_drive_alias || '我的云端硬盘',
          is_team_drive: false,
        });
        notify('success', '已添加个人云端硬盘');
        await onRefreshAll();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [config.google.personal_drive_alias, notify, onRefreshAll]
  );

  const handleDeleteAccount = useCallback(
    async (acc: GoogleAccount) => {
      if (
        !(await confirmDialog({
          title: '删除本地账号',
          message: `确认仅删除本地账号「${acc.name}」？（将自动从所属号池移出，不删云端 SA）`,
          confirmLabel: '确认删除',
        }))
      ) {
        return;
      }
      await runMutation(async () => {
        await accountsApi.deleteAccount(acc.id);
        notify('info', '账号已删除并从号池移出');
        await onRefreshAll();
      }, notify);
    },
    [confirmDialog, notify, onRefreshAll]
  );

  return (
    <>
      <Toolbar
        left={
          <span className="text-xs text-ink-muted">
            已绑定 <b>{accounts.length}</b> 个 Google 授权凭证（支持 OAuth 与 Service Account
            混编号池）
          </span>
        }
        right={
          <div className="inline-flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={accounts.length === 0}
              onClick={onOpenAuditModal}
              className={btnSecondaryCls}
              title="并发检测全部账号令牌状态并清理"
            >
              <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 检测无效账号
            </button>
            <button type="button" onClick={onOpenAddModal} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" /> 添加 OAuth 账号
            </button>
          </div>
        }
      />

      <Panel noPad>
        <AccountListFilters
          totalAccountsCount={accounts.length}
          oauthAccountsCount={listState.oauthAccountsCount}
          saAccountsCount={listState.saAccountsCount}
          pools={pools}
          typeFilter={listState.accTypeFilter}
          poolFilter={listState.accPoolFilter}
          search={listState.accSearch}
          onTypeFilterChange={listState.setTypeFilter}
          onPoolFilterChange={listState.setPoolFilter}
          onSearchChange={listState.setSearch}
        />

        <SelectedSaBatchBar
          selectedCount={listState.liveSelectedSas.length}
          onOpenCleanup={() => onOpenDirectCleanup(listState.liveSelectedSas)}
          onClearSelection={listState.clearSaSelection}
        />

        <ScrollableTable label="已授权账号列表">
          <thead>
            <tr>
              <th
                scope="col"
                className={`${tableThCls} w-11 lg:w-10 !px-0 lg:!px-2 !py-0 lg:!py-1.5 text-center`}
              >
                <Checkbox
                  aria-label="全选本页 SA 账号"
                  disabled={listState.pagedSaIds.length === 0}
                  checked={listState.allPagedSasChecked}
                  title={
                    listState.pagedSaIds.length > 0
                      ? '全选 / 取消本页 SA（用于联动清理流）'
                      : '本页无 SA 账号'
                  }
                  onChange={(e) => listState.toggleAllPagedSas(e.target.checked)}
                  className="text-indigo-600 focus-visible:ring-indigo-500"
                />
              </th>
              <th scope="col" className={tableThCls}>
                备注名称
              </th>
              <th scope="col" className={tableThCls}>
                账号邮箱
              </th>
              <th scope="col" className={tableThCls}>
                权限 / QPS
              </th>
              <th scope="col" className={tableThCls}>
                调度状态
              </th>
              <th scope="col" className={`${tableThCls} text-right`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody>
            {listState.filteredAccounts.length === 0 ? (
              <tr>
                <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
                  {accounts.length === 0 ? (
                    '暂无授权账号，点击右上角「添加 OAuth 账号」或切到「批量导入 SA」导入凭证'
                  ) : (
                    <div className="flex flex-col items-center gap-2">
                      <span>没有符合当前筛选条件的账号</span>
                      <button
                        type="button"
                        onClick={listState.resetFilters}
                        className={btnGhostCls}
                      >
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
                    personalDrive={isSa ? undefined : findPersonalDrive(drives, acc.id)}
                    saChecked={isSa && listState.selectedSaIds.includes(acc.id)}
                    isScanning={busyAccountId === acc.id}
                    onToggleSa={listState.toggleSaSelection}
                    onResetHealth={handleResetHealth}
                    onScanDrives={handleScanDrives}
                    onRemovePersonalDrive={handleRemovePersonalDrive}
                    onAddPersonalDrive={handleAddPersonalDrive}
                    onEdit={onEditAccount}
                    onDirectCleanup={(target) => onOpenDirectCleanup([target])}
                    onDelete={handleDeleteAccount}
                  />
                );
              })
            )}
          </tbody>
        </ScrollableTable>

        <AccountListPagination
          totalAccountsCount={accounts.length}
          filteredCount={listState.filteredAccounts.length}
          safePage={listState.safeAccPage}
          totalPages={listState.totalPages}
          pageSize={listState.accPageSize}
          visiblePageNumbers={listState.visiblePageNumbers}
          onPageChange={listState.setPage}
          onPageSizeChange={listState.setPageSize}
        />
      </Panel>
    </>
  );
}
