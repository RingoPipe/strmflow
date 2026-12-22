import { useCallback, useMemo, useState } from 'react';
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
import { CapsuleBar } from '../ui/CapsuleBar';
import { Checkbox } from '../ui/FormControls';
import { MetricStrip, MetricStripCell } from '../ui/PrecisionPrimitives';
import { Panel } from '../ui/Layout';
import { RingGauge } from '../ui/RingGauge';
import { ScrollableTable } from '../ui/ScrollableTable';
import { btnGhostCls, tableThCls } from '../ui/styles';
import { useConfirm } from '../ui/confirmContext';
import { isServiceAccount } from '../accounts/accountFilters';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { AccountListFilters } from './AccountListFilters';
import { AccountListPagination } from './AccountListPagination';
import { AccountMobileCard, AccountTableRow } from './AccountTableRow';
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
  onOpenAddModal: _onOpenAddModal,
  onOpenAuditModal: _onOpenAuditModal,
  onEditAccount,
  onOpenDirectCleanup,
  onDiscoveredDrives,
  onRefreshAll,
  notify,
}: AccountsListTabProps) {
  const confirmDialog = useConfirm();
  const [busyAccountId, setBusyAccountId] = useState('');

  const healthMap = useMemo(() => buildHealthMap(accountHealth), [accountHealth]);
  const driveNamesById = useMemo(
    () => new Map(drives.map((d) => [d.drive_id, d.drive_name])),
    [drives]
  );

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

  const healthStats = useMemo(() => {
    let healthy = 0;
    let restricted = 0;
    let cooling = 0;
    let dead = 0;
    let disabled = 0;
    for (const acc of accounts) {
      const health = healthMap.get(acc.id);
      const st = health?.status ?? (acc.enabled === false ? 'disabled' : 'healthy');
      if (st === 'disabled' || acc.enabled === false) disabled += 1;
      else if (st === 'dead') dead += 1;
      else if (st === 'cooling') cooling += 1;
      else if (
        st === 'restricted' ||
        (st === 'healthy' && (health?.denied_drives?.length ?? 0) > 0)
      )
        restricted += 1;
      else healthy += 1;
    }
    const total = Math.max(accounts.length, 1);
    const healthyPct = accounts.length === 0 ? 100 : Number(((healthy / total) * 100).toFixed(1));
    const pooledIds = new Set(pools.flatMap((p) => p.account_ids));
    const pooledCount = accounts.filter((a) => pooledIds.has(a.id)).length;
    const pooledPct = accounts.length === 0 ? 0 : Math.round((pooledCount / total) * 100);
    return { healthy, restricted, cooling, dead, disabled, healthyPct, pooledCount, pooledPct };
  }, [accounts, healthMap, pools]);

  const isMobile = useIsMobile();

  return (
    <div className="space-y-4 min-w-0 w-full max-w-full">
      <MetricStrip columns={4}>
        <MetricStripCell
          label="凭证总数"
          value={accounts.length}
          sub={`OAuth ${listState.oauthAccountsCount} · SA ${listState.saAccountsCount}`}
        />
        <MetricStripCell
          label="号池健康度"
          topRight={
            <span className="font-mono text-[11px] text-ink-success tabular-nums">
              {healthStats.healthy} / {accounts.length}
            </span>
          }
          value={
            <>
              {healthStats.healthyPct}
              <span className="ml-0.5 text-xs font-normal text-ink-muted">%</span>
            </>
          }
          right={
            <CapsuleBar
              title={`${healthStats.healthy} 健康 · ${healthStats.restricted} 受限 · ${healthStats.cooling} 冷却 · ${healthStats.dead} 失效${healthStats.disabled > 0 ? ` · ${healthStats.disabled} 停用` : ''}`}
              segments={
                accounts.length === 0
                  ? [{ key: 'empty', percent: 100, tone: 'neutral' }]
                  : [
                      {
                        key: 'good',
                        percent: (healthStats.healthy / accounts.length) * 100,
                        tone: 'good',
                      },
                      {
                        key: 'warn',
                        percent:
                          ((healthStats.cooling + healthStats.restricted) / accounts.length) * 100,
                        tone: 'warn',
                      },
                      {
                        key: 'bad',
                        percent: (healthStats.dead / accounts.length) * 100,
                        tone: 'bad',
                      },
                      {
                        key: 'disabled',
                        percent: (healthStats.disabled / accounts.length) * 100,
                        tone: 'neutral',
                      },
                    ]
              }
            />
          }
        />
        <MetricStripCell
          label="入池编排覆盖"
          value={
            <>
              {healthStats.pooledCount}
              <span className="text-xs font-normal text-ink-muted">/{accounts.length}</span>
            </>
          }
          right={
            <span className="inline-flex items-center gap-1.5">
              <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                {healthStats.pooledPct}%
              </span>
              <RingGauge
                percent={healthStats.pooledPct}
                size={19}
                tone="good"
                title={`已入池占比 ${healthStats.pooledPct}%`}
              />
            </span>
          }
        />
        <MetricStripCell
          label="异常 / 受限凭证"
          value={healthStats.cooling + healthStats.restricted + healthStats.dead}
          sub={`冷却 ${healthStats.cooling} · 受限 ${healthStats.restricted} · 失效 ${healthStats.dead}`}
        />
      </MetricStrip>

      <AccountListFilters
        totalAccountsCount={accounts.length}
        filteredCount={listState.filteredAccounts.length}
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

      <Panel noPad title="已授权账号" count={listState.filteredAccounts.length}>
        {isMobile ? (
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
                {accounts.length === 0 ? (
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
                })}
              </div>
            )}
          </div>
        ) : (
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
                      driveNamesById={driveNamesById}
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
        )}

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

      <SelectedSaBatchBar
        selectedCount={listState.liveSelectedSas.length}
        onOpenCleanup={() => onOpenDirectCleanup(listState.liveSelectedSas)}
        onClearSelection={listState.clearSaSelection}
      />
    </div>
  );
}
