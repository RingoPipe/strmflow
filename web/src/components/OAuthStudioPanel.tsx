import { Suspense, lazy, useMemo, useState } from 'react';
import {
  ChevronLeft,
  ChevronRight,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  ShieldOff,
  Trash2,
  X,
} from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  OAuthAppDraft,
} from '../types';
import { api } from '../api';
import { HealthBadge } from './account-pool/poolScalePresets';
import {
  Panel,
  Skeleton,
  Toolbar,
  UnderlineTabs,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from './UiPrimitives';
import {
  filterOAuthAccounts,
  filterServiceAccounts,
  hasGcpScope,
  hasOrgGroupScope,
  isServiceAccount,
} from './accounts/accountFilters';
import type { DiscoveredDrivesData } from './accounts/modals/DiscoveredDrivesModal';
import { getErrorMessage } from '../utils/error';
import { useActiveJobs } from '../stores/activeJobsStore';

const AccountPoolTab = lazy(() =>
  import('./AccountPoolTab').then((m) => ({ default: m.AccountPoolTab }))
);
const SaAutoProvisionTab = lazy(() =>
  import('./SaAutoProvisionTab').then((m) => ({ default: m.SaAutoProvisionTab }))
);
const ServiceAccountImportTab = lazy(() =>
  import('./accounts/modals/ServiceAccountImportTab').then((m) => ({
    default: m.ServiceAccountImportTab,
  }))
);
const AddAccountModal = lazy(() =>
  import('./accounts/modals/AddAccountModal').then((m) => ({ default: m.AddAccountModal }))
);
const EditAccountModal = lazy(() =>
  import('./accounts/modals/EditAccountModal').then((m) => ({ default: m.EditAccountModal }))
);
const DiscoveredDrivesModal = lazy(() =>
  import('./accounts/modals/DiscoveredDrivesModal').then((m) => ({
    default: m.DiscoveredDrivesModal,
  }))
);
const InvalidAccountAuditModal = lazy(() =>
  import('./AccountMaintenanceModals').then((m) => ({ default: m.InvalidAccountAuditModal }))
);
const DirectSaCleanupModal = lazy(() =>
  import('./accounts/modals/DirectSaCleanupModal').then((m) => ({
    default: m.DirectSaCleanupModal,
  }))
);

function TabLoadingFallback() {
  return (
    <div className="space-y-3 py-4">
      <Skeleton className="h-9 w-64" />
      <Skeleton className="h-36 w-full" />
    </div>
  );
}

export function OAuthStudioPanel({
  config,
  accounts,
  pools,
  accountHealth,
  accountDriveRoles = [],
  drives,
  activeJobs: activeJobsProp,
  onTriggerJobPoll,
  onSaveConfig: _onSaveConfig,
  onRefreshAll,
  notify,
}: {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles?: AccountDriveRole[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const storeActiveJobs = useActiveJobs();
  const activeJobs = activeJobsProp ?? storeActiveJobs;
  const [sectionTab, setSectionTab] = useState<'accounts' | 'pools' | 'auto_sa' | 'import_sa'>(
    'accounts'
  );
  const confirmDialog = useConfirm();
  const [showAddModal, setShowAddModal] = useState(false);
  const [addInitialScopeMode, setAddInitialScopeMode] = useState<
    OAuthAppDraft['scope_mode'] | undefined
  >(undefined);
  const [showAuditModal, setShowAuditModal] = useState(false);
  const [selectedSaIds, setSelectedSaIds] = useState<string[]>([]);
  const [directCleanupSas, setDirectCleanupSas] = useState<GoogleAccount[] | null>(null);
  const [editingAccount, setEditingAccount] = useState<GoogleAccount | null>(null);
  const [discovered, setDiscovered] = useState<DiscoveredDrivesData | null>(null);
  const [busy, setBusy] = useState('');

  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const saAccountsCount = useMemo(() => filterServiceAccounts(accounts).length, [accounts]);

  const [accTypeFilter, setAccTypeFilter] = useState<'all' | 'oauth' | 'sa'>('all');
  const [accPoolFilter, setAccPoolFilter] = useState<string>('all');
  const [accSearch, setAccSearch] = useState('');
  const [accPage, setAccPage] = useState(1);
  const [accPageSize, setAccPageSize] = useState(15);

  const pooledAccountIdSet = useMemo(() => {
    const set = new Set<string>();
    pools.forEach((p) => p.account_ids.forEach((id) => set.add(id)));
    return set;
  }, [pools]);

  const filteredAccounts = useMemo(() => {
    const q = accSearch.trim().toLowerCase();
    const targetPool =
      accPoolFilter !== 'all' && accPoolFilter !== '__unpooled__'
        ? pools.find((p) => p.id === accPoolFilter)
        : null;
    const poolSet = targetPool ? new Set(targetPool.account_ids) : null;

    return accounts.filter((acc) => {
      const isSa = isServiceAccount(acc);
      if (accTypeFilter === 'oauth' && isSa) return false;
      if (accTypeFilter === 'sa' && !isSa) return false;
      if (accPoolFilter === '__unpooled__' && pooledAccountIdSet.has(acc.id)) return false;
      if (poolSet && !poolSet.has(acc.id)) return false;
      if (q) {
        const hay = `${acc.name || ''} ${acc.email || ''} ${acc.sa_project_id || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [accounts, accTypeFilter, accPoolFilter, accSearch, pools, pooledAccountIdSet]);

  const totalPages = Math.max(1, Math.ceil(filteredAccounts.length / accPageSize));
  const safeAccPage = Math.min(accPage, totalPages);
  const pagedAccounts = useMemo(() => {
    const start = (safeAccPage - 1) * accPageSize;
    return filteredAccounts.slice(start, start + accPageSize);
  }, [filteredAccounts, safeAccPage, accPageSize]);

  const liveSelectedSas = useMemo(() => {
    const set = new Set(selectedSaIds);
    return accounts.filter((a) => isServiceAccount(a) && set.has(a.id));
  }, [accounts, selectedSaIds]);

  const pagedSaIds = useMemo(
    () => pagedAccounts.filter(isServiceAccount).map((a) => a.id),
    [pagedAccounts]
  );
  const allPagedSasChecked =
    pagedSaIds.length > 0 && pagedSaIds.every((id) => selectedSaIds.includes(id));

  const visiblePageNumbers = useMemo(() => {
    const items: (number | 'ellipsis')[] = [];
    if (totalPages <= 7) {
      for (let i = 1; i <= totalPages; i++) items.push(i);
      return items;
    }
    items.push(1);
    const left = Math.max(2, safeAccPage - 1);
    const right = Math.min(totalPages - 1, safeAccPage + 1);
    if (left > 2) items.push('ellipsis');
    for (let i = left; i <= right; i++) items.push(i);
    if (right < totalPages - 1) items.push('ellipsis');
    items.push(totalPages);
    return items;
  }, [totalPages, safeAccPage]);

  const healthMap = useMemo(() => {
    const m = new Map<string, AccountHealthSnapshot>();
    accountHealth.forEach((h) => m.set(h.account_id, h));
    return m;
  }, [accountHealth]);

  const handleScanDrives = async (accId: string) => {
    setBusy(accId);
    try {
      const res = await api.discoverDrives(accId);
      setDiscovered({ accountId: accId, email: res.email, shared_drives: res.shared_drives });
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="space-y-4">
      <UnderlineTabs
        active={sectionTab}
        onChange={setSectionTab}
        tabs={[
          { key: 'accounts', label: '账号列表', count: accounts.length },
          { key: 'pools', label: '号池与调度', count: pools.length },
          { key: 'auto_sa', label: '全自动 SA 向导' },
          { key: 'import_sa', label: '批量导入 SA' },
        ]}
      />

      {sectionTab === 'pools' && (
        <Suspense fallback={<TabLoadingFallback />}>
          <AccountPoolTab
            accounts={accounts}
            pools={pools}
            healthList={accountHealth}
            driveRoles={accountDriveRoles}
            drives={drives}
            activeJobs={activeJobs}
            onTriggerJobPoll={onTriggerJobPoll}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        </Suspense>
      )}

      {sectionTab === 'auto_sa' && (
        <Suspense fallback={<TabLoadingFallback />}>
          <SaAutoProvisionTab
            accounts={accounts}
            pools={pools}
            drives={drives}
            onOpenAddOAuth={(scopeMode) => {
              setAddInitialScopeMode(scopeMode);
              setShowAddModal(true);
            }}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        </Suspense>
      )}

      {sectionTab === 'import_sa' && (
        <Suspense fallback={<TabLoadingFallback />}>
          <ServiceAccountImportTab
            pools={pools}
            onImported={async () => {
              await onRefreshAll();
              setSectionTab('pools');
            }}
            notify={notify}
          />
        </Suspense>
      )}

      {sectionTab === 'accounts' && (
        <>
          <Toolbar
            left={
              <span className="text-xs text-ink-muted">
                已绑定 <b>{accounts.length}</b> 个 Google 授权凭证（支持 OAuth 与 Service Account 混编号池）
              </span>
            }
            right={
              <div className="inline-flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={accounts.length === 0}
                  onClick={() => setShowAuditModal(true)}
                  className={btnSecondaryCls}
                  title="并发实测全部账号令牌状态，识别失效/空壳账号并安全清理"
                >
                  <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 检测无效账号
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setAddInitialScopeMode(undefined);
                    setShowAddModal(true);
                  }}
                  className={btnPrimaryCls}
                >
                  <Plus className="h-3.5 w-3.5" /> 添加 OAuth 账号
                </button>
              </div>
            }
          />

          <Panel noPad>
            {/* 筛选与搜索栏 */}
            <div className="flex flex-wrap items-center justify-between gap-2.5 border-b border-slate-100 dark:border-zinc-800 px-4 py-2.5 bg-slate-50/50 dark:bg-zinc-900/40">
              <div className="flex flex-wrap items-center gap-2">
                <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs">
                  {(
                    [
                      { key: 'all', label: '全部', count: accounts.length },
                      { key: 'oauth', label: 'OAuth', count: oauthAccounts.length },
                      { key: 'sa', label: 'SA', count: saAccountsCount },
                    ] as const
                  ).map((item) => {
                    const active = accTypeFilter === item.key;
                    return (
                      <button
                        key={item.key}
                        type="button"
                        onClick={() => {
                          setAccTypeFilter(item.key);
                          setAccPage(1);
                        }}
                        className={`inline-flex items-center justify-center gap-1 rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-colors ${
                          active
                            ? 'bg-blue-600 text-white shadow-xs'
                            : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                        }`}
                      >
                        <span>{item.label}</span>
                        <span
                          className={`tabular-nums text-[11px] ${
                            active ? 'text-blue-100' : 'text-ink-muted'
                          }`}
                        >
                          {item.count}
                        </span>
                      </button>
                    );
                  })}
                </div>

                {pools.length > 0 && (
                  <select
                    value={accPoolFilter}
                    onChange={(e) => {
                      setAccPoolFilter(e.target.value);
                      setAccPage(1);
                    }}
                    className="h-11 lg:h-8 max-w-[220px] shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
                    aria-label="按号池筛选"
                  >
                    <option value="all">全部号池归属</option>
                    {pools.map((p) => (
                      <option key={p.id} value={p.id}>
                        号池：{p.name} ({p.account_ids.length})
                      </option>
                    ))}
                    <option value="__unpooled__">未入池账号</option>
                  </select>
                )}
              </div>

              <div className="relative flex-1 min-w-[190px] max-w-xs">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
                <input
                  type="text"
                  aria-label="搜索备注、邮箱或 GCP 项目"
                  value={accSearch}
                  onChange={(e) => {
                    setAccSearch(e.target.value);
                    setAccPage(1);
                  }}
                  placeholder="搜索备注 / 邮箱 / GCP 项目..."
                  className={`${inputCls} lg:h-8 pl-8 ${accSearch ? 'pr-11 lg:pr-7' : 'pr-3'} py-1 text-xs`}
                />
                {accSearch && (
                  <button
                    type="button"
                    aria-label="清空搜索"
                    onClick={() => {
                      setAccSearch('');
                      setAccPage(1);
                    }}
                    title="清空搜索"
                    className="absolute right-0 lg:right-2 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 text-ink-muted hover:text-ink-primary"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            </div>

            {/* SA 多选联动清理条 */}
            {liveSelectedSas.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 dark:border-zinc-800 bg-slate-50/80 dark:bg-zinc-900/70 px-4 py-2 text-xs">
                <span className="text-slate-700 dark:text-zinc-200">
                  已勾选 <b>{liveSelectedSas.length}</b> 个 SA，可直接发起联动清理（共享盘 / 群组 / 云端 SA / 本地记录）
                </span>
                <div className="inline-flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setDirectCleanupSas(liveSelectedSas)}
                    className="inline-flex h-7 items-center gap-1 rounded-md bg-red-600 hover:bg-red-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
                  >
                    <Trash2 className="h-3.5 w-3.5" /> 联动清理流 ({liveSelectedSas.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => setSelectedSaIds([])}
                    className="h-7 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
                  >
                    清空选择
                  </button>
                </div>
              </div>
            )}

            <div className="overflow-x-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={`${tableThCls} w-9`}>
                      <input
                        type="checkbox"
                        disabled={pagedSaIds.length === 0}
                        checked={allPagedSasChecked}
                        title={
                          pagedSaIds.length > 0
                            ? '全选 / 取消本页 SA（用于联动清理流）'
                            : '本页无 SA 账号'
                        }
                        onChange={(e) => {
                          if (e.target.checked) {
                            setSelectedSaIds((prev) => Array.from(new Set([...prev, ...pagedSaIds])));
                          } else {
                            const drop = new Set(pagedSaIds);
                            setSelectedSaIds((prev) => prev.filter((id) => !drop.has(id)));
                          }
                        }}
                        className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500 disabled:opacity-30"
                      />
                    </th>
                    <th className={tableThCls}>备注名称</th>
                    <th className={tableThCls}>账号邮箱</th>
                    <th className={tableThCls}>权限 / QPS</th>
                    <th className={tableThCls}>调度状态</th>
                    <th className={`${tableThCls} text-right`}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredAccounts.length === 0 ? (
                    <tr>
                      <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
                        {accounts.length === 0 ? (
                          '暂无授权账号，点击右上角「添加 OAuth 账号」或切到「批量导入 SA」导入凭证'
                        ) : (
                          <div className="flex flex-col items-center gap-2">
                            <span>没有符合当前筛选条件的账号</span>
                            <button
                              type="button"
                              onClick={() => {
                                setAccTypeFilter('all');
                                setAccPoolFilter('all');
                                setAccSearch('');
                                setAccPage(1);
                              }}
                              className={btnGhostCls}
                            >
                              重置筛选条件
                            </button>
                          </div>
                        )}
                      </td>
                    </tr>
                  ) : (
                    pagedAccounts.map((acc) => {
                      const isSa = isServiceAccount(acc);
                      const h = healthMap.get(acc.id);
                      const needReset = h && (h.status === 'cooling' || h.status === 'dead');
                      const saChecked = isSa && selectedSaIds.includes(acc.id);
                      return (
                        <tr
                          key={acc.id}
                          className={`hover:bg-slate-50 dark:hover:bg-zinc-800/60 transition-colors ${
                            saChecked ? 'bg-indigo-50/40 dark:bg-indigo-950/20' : ''
                          }`}
                        >
                          <td className={tableTdCls}>
                            {isSa ? (
                              <input
                                type="checkbox"
                                checked={saChecked}
                                title="勾选此 SA 参与联动清理流"
                                onChange={(e) => {
                                  if (e.target.checked) {
                                    setSelectedSaIds((prev) =>
                                      prev.includes(acc.id) ? prev : [...prev, acc.id]
                                    );
                                  } else {
                                    setSelectedSaIds((prev) => prev.filter((id) => id !== acc.id));
                                  }
                                }}
                                className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
                              />
                            ) : (
                              <span className="text-[10px] text-ink-subtle select-none">
                                —
                              </span>
                            )}
                          </td>
                          <td className={`${tableTdCls} font-semibold whitespace-nowrap`}>
                            <div className="flex items-center gap-1.5">
                              <span>{acc.name}</span>
                              <span
                                className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                  isSa
                                    ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                    : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
                                }`}
                              >
                                {isSa ? 'SA' : 'OAuth'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                            <div>{acc.email || '-'}</div>
                            {isSa && acc.sa_project_id && (
                              <div className="text-[10px] text-ink-muted">{acc.sa_project_id}</div>
                            )}
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span
                                className={`rounded px-2 py-0.5 text-xs font-medium ${
                                  acc.read_only_lock
                                    ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                                    : 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300'
                                }`}
                              >
                                {acc.read_only_lock ? '只读' : '读写'}
                              </span>
                              {!isSa && hasGcpScope(acc) && (
                                <span className="rounded bg-indigo-50 dark:bg-indigo-950/60 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300">
                                  GCP建号
                                </span>
                              )}
                              {!isSa && hasOrgGroupScope(acc) && (
                                <span className="rounded bg-purple-50 dark:bg-purple-950/60 px-1.5 py-0.5 text-[10px] font-medium text-purple-700 dark:text-purple-300">
                                  组织群组
                                </span>
                              )}
                              <span className="font-mono text-[11px] text-ink-muted">
                                {acc.qps_limit ? `${acc.qps_limit} QPS` : '全局 QPS'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="inline-flex items-center gap-1.5">
                              <HealthBadge health={h} />
                              {needReset && (
                                <button
                                  type="button"
                                  title="重置冷却/异常状态"
                                  onClick={async () => {
                                    await api.resetAccountHealth(acc.id);
                                    notify('info', `已重置「${acc.name}」的调度状态`);
                                    await onRefreshAll();
                                  }}
                                  className="text-ink-muted hover:text-blue-600"
                                >
                                  <RotateCcw className="h-3.5 w-3.5" />
                                </button>
                              )}
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                disabled={busy === acc.id}
                                onClick={() => handleScanDrives(acc.id)}
                                className={btnGhostCls}
                              >
                                <Search className="h-3.5 w-3.5" />
                                {busy === acc.id ? '扫描中...' : '扫描共享盘'}
                              </button>
                              {!isSa &&
                                (() => {
                                  const personalDrive = drives.find(
                                    (d) => d.drive_id === 'root' && d.account_id === acc.id
                                  );
                                  return personalDrive ? (
                                    <button
                                      type="button"
                                      onClick={async () => {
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
                                          await api.deleteDrive(personalDrive.drive_id);
                                          notify('info', '已取消添加个人云端硬盘');
                                          await onRefreshAll();
                                        } catch (e: unknown) {
                                          notify('error', getErrorMessage(e));
                                        }
                                      }}
                                      className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-7 rounded-md border border-emerald-200 dark:border-emerald-800/80 bg-emerald-50/70 dark:bg-emerald-950/40 px-2.5 text-xs font-medium text-emerald-700 dark:text-emerald-300 hover:border-red-300 hover:bg-red-50 hover:text-red-600 dark:hover:border-red-800 dark:hover:bg-red-950/50 dark:hover:text-red-300 transition-colors"
                                      title="点击取消添加个人云端硬盘"
                                    >
                                      移除个人盘
                                    </button>
                                  ) : (
                                    <button
                                      type="button"
                                      onClick={async () => {
                                        try {
                                          await api.saveDrive({
                                            drive_id: 'root',
                                            account_id: acc.id,
                                            drive_name:
                                              config.google.personal_drive_alias || '我的云端硬盘',
                                            is_team_drive: false,
                                          });
                                          notify('success', '已添加个人云端硬盘');
                                          await onRefreshAll();
                                        } catch (e: unknown) {
                                          notify('error', getErrorMessage(e));
                                        }
                                      }}
                                      className={btnGhostCls}
                                    >
                                      + 个人盘
                                    </button>
                                  );
                                })()}
                              <button
                                type="button"
                                onClick={() => setEditingAccount(acc)}
                                className={btnGhostCls}
                              >
                                <Pencil className="h-3.5 w-3.5" /> 编辑
                              </button>
                              {isSa && (
                                <button
                                  type="button"
                                  onClick={() => setDirectCleanupSas([acc])}
                                  className={btnGhostCls}
                                  title="无需建号池，直接联动清理此 SA 的共享盘权限 / 群组 / GCP 云端 / 号池与本地记录"
                                >
                                  <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 清理流
                                </button>
                              )}
                              <button
                                type="button"
                                aria-label={`删除账号 ${acc.name}`}
                                onClick={async () => {
                                  if (
                                    !(await confirmDialog({
                                      title: '删除本地账号',
                                      message: `确认仅删除本地账号「${acc.name}」？（将自动从所属号池移出，不删云端 SA）`,
                                      confirmLabel: '确认删除',
                                    }))
                                  )
                                    return;
                                  await api.deleteAccount(acc.id);
                                  notify('info', '账号已删除并从号池移出');
                                  await onRefreshAll();
                                }}
                                title="仅删除本地账号记录（自动移出所属号池）"
                                className={btnDangerCls}
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </div>
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>

            {/* 分页条 */}
            {filteredAccounts.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-100 dark:border-zinc-800 px-4 py-2.5 text-xs text-ink-muted bg-slate-50/40 dark:bg-zinc-900/30">
                <div className="tabular-nums">
                  显示第{' '}
                  <b className="text-slate-700 dark:text-zinc-200">
                    {(safeAccPage - 1) * accPageSize + 1}
                  </b>
                  –
                  <b className="text-slate-700 dark:text-zinc-200">
                    {Math.min(safeAccPage * accPageSize, filteredAccounts.length)}
                  </b>{' '}
                  条，共{' '}
                  <b className="text-slate-700 dark:text-zinc-200">{filteredAccounts.length}</b> 条
                  {filteredAccounts.length !== accounts.length && (
                    <span className="ml-1 text-ink-muted">
                      （全部 {accounts.length} 条）
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <select
                    value={accPageSize}
                    onChange={(e) => {
                      setAccPageSize(Number(e.target.value));
                      setAccPage(1);
                    }}
                    className="h-7 shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
                    aria-label="每页条数"
                  >
                    {[15, 30, 50, 100].map((n) => (
                      <option key={n} value={n}>
                        {n} 条 / 页
                      </option>
                    ))}
                  </select>

                  <div className="inline-flex items-center gap-1">
                    <button
                      type="button"
                      disabled={safeAccPage <= 1}
                      onClick={() => setAccPage((p) => Math.max(1, p - 1))}
                      className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
                      title="上一页"
                    >
                      <ChevronLeft className="h-3.5 w-3.5" />
                      上一页
                    </button>

                    {visiblePageNumbers.map((item, idx) =>
                      item === 'ellipsis' ? (
                        <span
                          key={`el-${idx}`}
                          className="px-1.5 text-ink-muted select-none"
                        >
                          …
                        </span>
                      ) : (
                        <button
                          key={item}
                          type="button"
                          onClick={() => setAccPage(item)}
                          className={`h-7 min-w-[28px] rounded-md px-2 text-xs font-medium tabular-nums transition-colors ${
                            item === safeAccPage
                              ? 'bg-blue-600 text-white shadow-xs'
                              : 'border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
                          }`}
                        >
                          {item}
                        </button>
                      )
                    )}

                    <button
                      type="button"
                      disabled={safeAccPage >= totalPages}
                      onClick={() => setAccPage((p) => Math.min(totalPages, p + 1))}
                      className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
                      title="下一页"
                    >
                      下一页
                      <ChevronRight className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              </div>
            )}
          </Panel>
        </>
      )}

      <Suspense fallback={null}>
        {/* 扫描到的共享盘选择弹窗 */}
        {discovered && (
          <DiscoveredDrivesModal
            discovered={discovered}
            drives={drives}
            onClose={() => setDiscovered(null)}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        )}

        {/* 编辑已有账号弹窗 */}
        {editingAccount && (
          <EditAccountModal
            key={editingAccount.id}
            account={editingAccount}
            accounts={accounts}
            drives={drives}
            accountDriveRoles={accountDriveRoles}
            onClose={() => setEditingAccount(null)}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        )}

        {/* 添加账号三合一模态框 */}
        {showAddModal && (
          <AddAccountModal
            config={config}
            accounts={accounts}
            initialScopeMode={addInitialScopeMode}
            onClose={() => setShowAddModal(false)}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        )}

        {/* 全部账号 · 无效账号巡检与清理弹窗 */}
        {showAuditModal && (
          <InvalidAccountAuditModal
            onClose={() => setShowAuditModal(false)}
            onCleaned={onRefreshAll}
            notify={notify}
          />
        )}

        {/* 账号列表单/多选 SA 直通联动清理流弹窗 */}
        {directCleanupSas && directCleanupSas.length > 0 && (
          <DirectSaCleanupModal
            selectedSas={directCleanupSas}
            accounts={accounts}
            pools={pools}
            drives={drives}
            activeJobs={activeJobs}
            onTriggerJobPoll={onTriggerJobPoll}
            onClose={() => setDirectCleanupSas(null)}
            onCleaned={async () => {
              setSelectedSaIds([]);
              await onRefreshAll();
            }}
            notify={notify}
          />
        )}
      </Suspense>
    </div>
  );
}
