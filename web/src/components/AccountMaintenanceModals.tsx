import { useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  Loader2,
  RefreshCw,
  ShieldAlert,
  Trash2,
} from 'lucide-react';
import type {
  AccountAuditResp,
  AccountPool,
  ActiveJob,
  CleanupInvalidAccountsResp,
  DriveRecord,
  GoogleAccount,
  SaCleanupReport,
} from '../types';
import { api } from '../api';
import {
  CopyButton,
  Modal,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  tableTdCls,
  tableThCls,
} from './UiPrimitives';

function auditStatusBadge(status: string): { label: string; cls: string } {
  switch (status) {
    case 'ok':
      return {
        label: '正常',
        cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
      };
    case 'dead':
      return {
        label: '确定失效',
        cls: 'bg-red-50 text-red-700 dark:bg-red-950/60 dark:text-red-300',
      };
    case 'no_drive_access':
      return {
        label: '无网盘权限',
        cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
      };
    case 'transient_error':
      return {
        label: '临时异常',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
    default:
      return {
        label: status || '未知',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
  }
}

export function InvalidAccountAuditModal({
  poolId = '',
  poolName = '',
  onClose,
  onCleaned,
  notify,
}: {
  poolId?: string;
  poolName?: string;
  onClose: () => void;
  onCleaned: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [loading, setLoading] = useState(true);
  const [audit, setAudit] = useState<AccountAuditResp | null>(null);
  const [filterMode, setFilterMode] = useState<'abnormal' | 'dead' | 'no_drive' | 'all'>('abnormal');
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [cleanupMode, setCleanupMode] = useState<'remove_from_pool' | 'delete_accounts'>(
    poolId ? 'remove_from_pool' : 'delete_accounts'
  );
  const [cleaning, setCleaning] = useState(false);
  const [cleanRes, setCleanRes] = useState<CleanupInvalidAccountsResp | null>(null);

  const runAudit = async () => {
    setLoading(true);
    setCleanRes(null);
    try {
      const res = await api.auditAccounts(poolId);
      setAudit(res);
      // Pre-select ONLY permanently dead accounts that are NOT primary drive accounts
      const autoPick = res.items
        .filter((it) => it.status === 'dead' && !it.is_drive_primary)
        .map((it) => it.account_id);
      setSelectedIds(autoPick);
      if (
        res.dead_count === 0 &&
        res.no_drive_count === 0 &&
        res.transient_count === 0
      ) {
        setFilterMode('all');
      } else {
        setFilterMode('abnormal');
      }
    } catch (e: any) {
      notify('error', e.message || '账号巡检失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void runAudit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [poolId]);

  const filteredItems = useMemo(() => {
    if (!audit) return [];
    return audit.items.filter((it) => {
      if (filterMode === 'abnormal') return it.status !== 'ok';
      if (filterMode === 'dead') return it.status === 'dead';
      if (filterMode === 'no_drive') return it.status === 'no_drive_access';
      return true;
    });
  }, [audit, filterMode]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const hasDangling = (audit?.dangling_account_ids.length || 0) > 0;
  const canExecute = !loading && !cleaning && (selectedIds.length > 0 || hasDangling);

  const handleExecuteCleanup = async () => {
    if (!canExecute) return;
    const actionText =
      cleanupMode === 'remove_from_pool'
        ? `从号池「${poolName}」移出所选 ${selectedIds.length} 个账号`
        : `彻底删除本地所选 ${selectedIds.length} 个账号（同时自动移出所有所属号池，不动云端文件）`;
    if (
      selectedIds.length > 0 &&
      !confirm(`确认${actionText}？${hasDangling ? `（同步清理 ${audit?.dangling_account_ids.length} 条悬空引用）` : ''}`)
    ) {
      return;
    }
    setCleaning(true);
    try {
      const res = await api.cleanupInvalidAccounts({
        account_ids: selectedIds,
        pool_id: poolId,
        mode: cleanupMode,
        prune_dangling_refs: true,
        allow_bound_drives: false,
      });
      setCleanRes(res);
      notify(
        'success',
        cleanupMode === 'remove_from_pool'
          ? `已从号池移出 ${res.removed_from_pool} 个无效账号${res.dangling_pruned > 0 ? `，清理 ${res.dangling_pruned} 条悬空引用` : ''}`
          : `已删除 ${res.deleted_count} 个无效本地账号${res.dangling_pruned > 0 ? `，清理 ${res.dangling_pruned} 条悬空引用` : ''}`
      );
      await onCleaned();
      await runAudit();
    } catch (e: any) {
      notify('error', e.message || '清理无效账号失败');
    } finally {
      setCleaning(false);
    }
  };

  return (
    <Modal
      title={poolId ? `无效账号巡检与清理 · 号池「${poolName}」` : '全部账号 · 无效账号巡检与清理'}
      widthCls="max-w-5xl"
      onClose={() => !cleaning && onClose()}
      footer={
        <div className="flex flex-wrap items-center justify-between gap-2 w-full">
          <div className="text-xs text-slate-500 dark:text-zinc-400">
            {audit && (
              <>
                已勾选 <b className="text-slate-800 dark:text-zinc-100">{selectedIds.length}</b> 个账号
                {hasDangling && (
                  <span className="ml-2 text-amber-600 dark:text-amber-400">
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
              onClick={() => void runAudit()}
              className={btnSecondaryCls}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
              重新检测
            </button>
            <button
              type="button"
              disabled={cleaning}
              onClick={onClose}
              className={btnSecondaryCls}
            >
              关闭
            </button>
            <button
              type="button"
              disabled={!canExecute}
              onClick={() => void handleExecuteCleanup()}
              className={btnDangerCls}
            >
              {cleaning ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Trash2 className="h-3.5 w-3.5" />
              )}
              {cleaning
                ? '清理中...'
                : cleanupMode === 'remove_from_pool'
                ? `移出号池 (${selectedIds.length})`
                : `清理所选账号 (${selectedIds.length})`}
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3 text-xs">
        {loading && !audit ? (
          <div className="flex flex-col items-center justify-center gap-2 py-12 text-slate-500 dark:text-zinc-400">
            <Loader2 className="h-6 w-6 animate-spin text-blue-600" />
            <div>正在并发实测每个账号的 Google 令牌签发状态（12 并发，通常 2–4 秒完成）...</div>
          </div>
        ) : audit ? (
          <>
            {/* KPI 汇总卡片 */}
            <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2">
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">检测总数</div>
                <div className="mt-0.5 text-lg font-semibold tabular-nums text-slate-800 dark:text-zinc-100">
                  {audit.total}
                </div>
              </div>
              <div className="rounded-lg border border-emerald-200/70 dark:border-emerald-900/60 bg-emerald-50/60 dark:bg-emerald-950/30 px-3 py-2">
                <div className="text-[11px] text-emerald-700 dark:text-emerald-300">正常可用</div>
                <div className="mt-0.5 text-lg font-semibold tabular-nums text-emerald-700 dark:text-emerald-300">
                  {audit.ok_count}
                </div>
              </div>
              <div className="rounded-lg border border-red-200/70 dark:border-red-900/60 bg-red-50/60 dark:bg-red-950/30 px-3 py-2">
                <div className="text-[11px] text-red-700 dark:text-red-300">确定失效 (dead)</div>
                <div className="mt-0.5 text-lg font-semibold tabular-nums text-red-700 dark:text-red-300">
                  {audit.dead_count}
                </div>
              </div>
              <div className="rounded-lg border border-amber-200/70 dark:border-amber-900/60 bg-amber-50/60 dark:bg-amber-950/30 px-3 py-2">
                <div className="text-[11px] text-amber-700 dark:text-amber-300">无共享盘权限</div>
                <div className="mt-0.5 text-lg font-semibold tabular-nums text-amber-700 dark:text-amber-300">
                  {audit.no_drive_count}
                </div>
              </div>
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2">
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">临时网络异常</div>
                <div className="mt-0.5 text-lg font-semibold tabular-nums text-slate-700 dark:text-zinc-200">
                  {audit.transient_count}
                </div>
              </div>
            </div>

            {hasDangling && (
              <div className="flex items-center gap-2 rounded-md border border-amber-200 dark:border-amber-800 bg-amber-50/70 dark:bg-amber-950/40 px-3 py-2 text-amber-800 dark:text-amber-200">
                <AlertTriangle className="h-4 w-4 shrink-0" />
                <span>
                  检测到 <b>{audit.dangling_account_ids.length}</b> 条号池悬空账号引用（指向已被删除的账号 ID），点击右下角清理按钮将一并自动修剪。
                </span>
              </div>
            )}

            {cleanRes && (
              <div className="flex flex-wrap items-center gap-2 rounded-md border border-emerald-200 dark:border-emerald-800 bg-emerald-50/70 dark:bg-emerald-950/40 px-3 py-2 text-emerald-800 dark:text-emerald-200">
                <CheckCircle2 className="h-4 w-4 shrink-0" />
                <span>
                  上次清理完成：删除本地账号 <b>{cleanRes.deleted_count}</b>，移出号池{' '}
                  <b>{cleanRes.removed_from_pool}</b>，修剪悬空引用 <b>{cleanRes.dangling_pruned}</b>
                  {cleanRes.skipped_bound.length > 0 && (
                    <span className="ml-2 text-amber-700 dark:text-amber-300">
                      （已跳过 {cleanRes.skipped_bound.length} 个正在充当网盘主账号的受保护记录）
                    </span>
                  )}
                </span>
              </div>
            )}

            {/* 过滤栏与清理方式 */}
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5">
                  {(
                    [
                      {
                        key: 'abnormal',
                        label: '仅看异常',
                        cnt: audit.dead_count + audit.no_drive_count + audit.transient_count,
                      },
                      { key: 'dead', label: '确定失效', cnt: audit.dead_count },
                      { key: 'no_drive', label: '无网盘权限', cnt: audit.no_drive_count },
                      { key: 'all', label: '全部', cnt: audit.total },
                    ] as const
                  ).map((tab) => (
                    <button
                      key={tab.key}
                      type="button"
                      onClick={() => setFilterMode(tab.key)}
                      className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                        filterMode === tab.key
                          ? 'bg-blue-600 text-white'
                          : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                      }`}
                    >
                      {tab.label} <span className="tabular-nums opacity-80">{tab.cnt}</span>
                    </button>
                  ))}
                </div>

                <button
                  type="button"
                  onClick={() =>
                    setSelectedIds(
                      audit.items
                        .filter((i) => i.status === 'dead' && !i.is_drive_primary)
                        .map((i) => i.account_id)
                    )
                  }
                  className="text-blue-600 hover:underline dark:text-blue-400"
                >
                  全选确定失效
                </button>
                <span className="text-slate-300 dark:text-zinc-700">|</span>
                <button
                  type="button"
                  onClick={() => setSelectedIds([])}
                  className="text-slate-500 hover:underline dark:text-zinc-400"
                >
                  清空勾选
                </button>
              </div>

              {poolId && (
                <div className="inline-flex items-center gap-2">
                  <span className="text-slate-500 dark:text-zinc-400">清理方式：</span>
                  <select
                    value={cleanupMode}
                    onChange={(e) =>
                      setCleanupMode(e.target.value as 'remove_from_pool' | 'delete_accounts')
                    }
                    className="h-7 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
                  >
                    <option value="remove_from_pool">仅从本号池移出（保留本地账号）</option>
                    <option value="delete_accounts">从号池移出并彻底删除本地账号</option>
                  </select>
                </div>
              )}
            </div>

            {/* 巡检结果表格 */}
            <div className="max-h-[44vh] overflow-y-auto rounded-lg border border-slate-200 dark:border-zinc-800">
              <table className="w-full border-collapse">
                <thead className="sticky top-0 z-10 bg-slate-50 dark:bg-zinc-900 shadow-xs">
                  <tr>
                    <th className={`${tableThCls} w-9`}>选</th>
                    <th className={tableThCls}>账号</th>
                    <th className={tableThCls}>状态 / 延迟</th>
                    <th className={tableThCls}>号池与网盘绑定</th>
                    <th className={tableThCls}>检测详情</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredItems.length === 0 ? (
                    <tr>
                      <td colSpan={5} className="py-10 text-center text-slate-400">
                        {filterMode === 'abnormal'
                          ? '全部账号凭证均正常，未检测到失效账号'
                          : '当前筛选下没有记录'}
                      </td>
                    </tr>
                  ) : (
                    filteredItems.map((it) => {
                      const badge = auditStatusBadge(it.status);
                      const checked = selectedSet.has(it.account_id);
                      const isSa = it.auth_type === 'service_account';
                      const lockedPrimary =
                        cleanupMode === 'delete_accounts' && it.is_drive_primary;
                      return (
                        <tr
                          key={it.account_id}
                          className="border-t border-slate-100 dark:border-zinc-800/80 hover:bg-slate-50/70 dark:hover:bg-zinc-800/40"
                        >
                          <td className={tableTdCls}>
                            <input
                              type="checkbox"
                              disabled={lockedPrimary}
                              checked={checked && !lockedPrimary}
                              title={
                                lockedPrimary
                                  ? '该账号正在充当网盘主账号，受保护禁止批量删除'
                                  : '勾选清理'
                              }
                              onChange={(e) => {
                                if (e.target.checked) {
                                  setSelectedIds((prev) =>
                                    prev.includes(it.account_id) ? prev : [...prev, it.account_id]
                                  );
                                } else {
                                  setSelectedIds((prev) =>
                                    prev.filter((x) => x !== it.account_id)
                                  );
                                }
                              }}
                              className="rounded border-slate-300 text-red-600 focus:ring-red-500 disabled:opacity-40"
                            />
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="flex items-center gap-1.5 font-medium text-slate-800 dark:text-zinc-100">
                              <span>{it.name}</span>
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
                            <div className="font-mono text-[11px] text-slate-500 dark:text-zinc-400">
                              {it.email || '-'}
                            </div>
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <span
                              className={`inline-block rounded px-2 py-0.5 text-[11px] font-medium ${badge.cls}`}
                            >
                              {badge.label}
                            </span>
                            <div className="mt-0.5 font-mono text-[10px] text-slate-400 tabular-nums">
                              {it.latency_ms} ms
                            </div>
                          </td>
                          <td className={tableTdCls}>
                            <div className="flex flex-wrap gap-1">
                              {it.pool_names.length > 0 ? (
                                it.pool_names.map((pn) => (
                                  <span
                                    key={pn}
                                    className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300"
                                  >
                                    池：{pn}
                                  </span>
                                ))
                              ) : (
                                <span className="text-[10px] text-slate-400">未入池</span>
                              )}
                              {it.bound_drives.map((bd) => (
                                <span
                                  key={bd}
                                  className="rounded bg-amber-100 dark:bg-amber-950/60 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:text-amber-300"
                                >
                                  绑定：{bd}
                                </span>
                              ))}
                            </div>
                          </td>
                          <td className={`${tableTdCls} max-w-md`}>
                            <div className="text-[11px] text-slate-600 dark:text-zinc-300 break-words leading-relaxed">
                              {it.reason}
                            </div>
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>
          </>
        ) : null}
      </div>
    </Modal>
  );
}

export function DirectSaCleanupModal({
  selectedSas,
  accounts,
  pools,
  drives,
  onClose,
  onCleaned,
  notify,
}: {
  selectedSas: GoogleAccount[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  onClose: () => void;
  onCleaned: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const oauthAccounts = useMemo(
    () => accounts.filter((a) => (a.auth_type || 'oauth') === 'oauth'),
    [accounts]
  );
  const rwAdminAccounts = useMemo(
    () => oauthAccounts.filter((a) => a.enabled !== false && !a.read_only_lock),
    [oauthAccounts]
  );
  const gcpAccounts = useMemo(
    () =>
      oauthAccounts.filter((a) =>
        (a.oauth_scopes || '').toLowerCase().includes('cloud-platform')
      ),
    [oauthAccounts]
  );
  const orgGroupAccounts = useMemo(
    () =>
      oauthAccounts.filter((a) => {
        const sc = (a.oauth_scopes || '').toLowerCase();
        return sc.includes('admin.directory.group') || sc.includes('cloud-identity.groups');
      }),
    [oauthAccounts]
  );
  const sharedDrives = useMemo(() => drives.filter((d) => d.is_team_drive), [drives]);

  const affectedPools = useMemo(() => {
    const idSet = new Set(selectedSas.map((s) => s.id));
    return pools.filter((p) => p.account_ids.some((id) => idSet.has(id)));
  }, [selectedSas, pools]);

  const [revokeDrive, setRevokeDrive] = useState(true);
  const [driveAdminId, setDriveAdminId] = useState(
    () => rwAdminAccounts[0]?.id || oauthAccounts[0]?.id || ''
  );
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(() =>
    sharedDrives.map((d) => d.drive_id)
  );
  const [removeFromGroup, setRemoveFromGroup] = useState(false);
  const [groupEmail, setGroupEmail] = useState('');
  const [orgGroupAdminId, setOrgGroupAdminId] = useState(
    () => orgGroupAccounts[0]?.id || ''
  );
  const [freeGroups, setFreeGroups] = useState<
    { email: string; drive_names: string[]; source: string; manage_url: string }[]
  >([]);
  const [deleteGcpSas, setDeleteGcpSas] = useState(true);
  const [gcpAccountId, setGcpAccountId] = useState(
    () => gcpAccounts[0]?.id || oauthAccounts[0]?.id || ''
  );
  const [deleteLocalSas, setDeleteLocalSas] = useState(true);

  const [busy, setBusy] = useState<'' | 'preview' | 'execute'>('');
  const [report, setReport] = useState<SaCleanupReport | null>(null);
  const [activeJob, setActiveJob] = useState<ActiveJob | null>(null);

  useEffect(() => {
    if (!driveAdminId) return;
    api
      .listFreeGroups(driveAdminId)
      .then((list) => setFreeGroups(list || []))
      .catch(() => {});
  }, [driveAdminId]);

  useEffect(() => {
    if (busy !== 'execute') {
      setActiveJob(null);
      return;
    }
    const timer = window.setInterval(async () => {
      try {
        const jobs = await api.listActiveJobs();
        const hit = jobs.find((j) => j.kind === 'sa_cleanup');
        if (hit) setActiveJob(hit);
      } catch {
        // ignore transient poll errors
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [busy]);

  const buildReq = (dryRun: boolean) => ({
    dry_run: dryRun,
    pool_id: '',
    account_ids: selectedSas.map((s) => s.id),
    revoke_drive_permissions: revokeDrive,
    drive_admin_account_id: driveAdminId,
    drive_ids: selectedDriveIds,
    group_email: groupEmail.trim(),
    remove_from_org_group: removeFromGroup,
    delete_org_group: false, // locked OFF in individual SA mode
    org_group_account_id: orgGroupAdminId,
    delete_gcp_sas: deleteGcpSas,
    gcp_account_id: gcpAccountId,
    delete_local_sas: deleteLocalSas,
    delete_pool: false, // locked OFF in individual SA mode
  });

  const handlePreview = async () => {
    setBusy('preview');
    try {
      const rep = await api.cleanupSaProvision(buildReq(true));
      setReport(rep);
    } catch (e: any) {
      notify('error', e.message || '清理预览失败');
    } finally {
      setBusy('');
    }
  };

  const handleExecute = async () => {
    if (
      !confirm(
        `确认对所选 ${selectedSas.length} 个 SA 执行联动清理？\n（仅清理所选 SA，绝不会移除整个群组或删除号池本身）`
      )
    ) {
      return;
    }
    setBusy('execute');
    try {
      const rep = await api.cleanupSaProvision(buildReq(false));
      setReport(rep);
      notify(
        'success',
        `联动清理完成：收回共享盘 ${rep.drive_revoked}、移出群组 ${rep.org_group_members_removed}、删 GCP SA ${rep.gcp_sas_deleted}、删本地 SA ${rep.local_sas_deleted}`
      );
      await onCleaned();
    } catch (e: any) {
      notify('error', e.message || '执行联动清理失败');
    } finally {
      setBusy('');
    }
  };

  const saEmailsText = useMemo(
    () => selectedSas.map((s) => s.email).filter(Boolean).join('\n'),
    [selectedSas]
  );

  return (
    <Modal
      title={`SA 单/多选联动清理流（已选 ${selectedSas.length} 个 SA · 无需建号池）`}
      widthCls="max-w-4xl"
      onClose={() => !busy && onClose()}
      footer={
        <div className="flex flex-wrap items-center justify-between gap-2 w-full">
          <span className="text-[11px] text-slate-500 dark:text-zinc-400">
            安全保护：本模式仅针对所选 SA 执行清理，绝不删除整个号池或将整个群组踢出共享盘
          </span>
          <div className="inline-flex items-center gap-2">
            <button
              type="button"
              disabled={Boolean(busy)}
              onClick={onClose}
              className={btnSecondaryCls}
            >
              关闭
            </button>
            <button
              type="button"
              disabled={Boolean(busy)}
              onClick={() => void handlePreview()}
              className={btnPrimaryCls}
            >
              {busy === 'preview' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              第一步：干跑预览
            </button>
            {report && report.dry_run && (
              <button
                type="button"
                disabled={Boolean(busy)}
                onClick={() => void handleExecute()}
                className={btnDangerCls}
              >
                {busy === 'execute' ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" />
                )}
                第二步：确认执行清理
              </button>
            )}
          </div>
        </div>
      }
    >
      <div className="space-y-3 text-xs">
        {/* 目标 SA 摘要 */}
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-1.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="font-semibold text-slate-800 dark:text-zinc-100">
              待清理目标：{selectedSas.length} 个 Service Account
              {affectedPools.length > 0 && (
                <span className="ml-2 font-normal text-slate-500 dark:text-zinc-400">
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
                className="rounded border border-indigo-200/70 dark:border-indigo-900/60 bg-white dark:bg-zinc-900 px-2 py-0.5 font-mono text-[11px] text-slate-700 dark:text-zinc-300"
              >
                {sa.name}
              </span>
            ))}
          </div>
        </div>

        {/* 4 阶段配置 */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {/* 阶段 1 */}
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2">
            <label className="flex items-center gap-2 font-semibold text-slate-800 dark:text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={revokeDrive}
                onChange={(e) => {
                  setRevokeDrive(e.target.checked);
                  setReport(null);
                }}
              />
              阶段 1 · 收回共享盘直加权限
            </label>
            <div className="text-[11px] text-slate-500 dark:text-zinc-400">
              仅收回所选 SA 的个人直加记录，不会把任何群组踢出共享盘。
            </div>
            {revokeDrive && (
              <div className="space-y-2 pt-1">
                <select
                  value={driveAdminId}
                  onChange={(e) => {
                    setDriveAdminId(e.target.value);
                    setReport(null);
                  }}
                  className={`${selectCls} h-8 text-xs`}
                >
                  <option value="">-- 选择共享盘管理员 --</option>
                  {oauthAccounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name} ({a.email}){a.read_only_lock ? ' [只读锁]' : ''}
                    </option>
                  ))}
                </select>
                <div className="flex flex-wrap gap-1.5">
                  {sharedDrives.map((d) => {
                    const checked = selectedDriveIds.includes(d.drive_id);
                    return (
                      <label
                        key={d.drive_id}
                        className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[11px] cursor-pointer"
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={(e) => {
                            setSelectedDriveIds(
                              e.target.checked
                                ? [...selectedDriveIds, d.drive_id]
                                : selectedDriveIds.filter((x) => x !== d.drive_id)
                            );
                            setReport(null);
                          }}
                        />
                        {d.drive_name}
                      </label>
                    );
                  })}
                </div>
              </div>
            )}
          </div>

          {/* 阶段 2 */}
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2">
            <label className="flex items-center gap-2 font-semibold text-slate-800 dark:text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={removeFromGroup}
                onChange={(e) => {
                  setRemoveFromGroup(e.target.checked);
                  setReport(null);
                }}
              />
              阶段 2 · 从群组移出所选 SA
            </label>
            <div className="text-[11px] text-slate-500 dark:text-zinc-400">
              域名组织群组支持 API 自动移出；免费 @googlegroups.com 群组提供直达管理页手动勾选移除。
            </div>
            {removeFromGroup && (
              <div className="space-y-2 pt-1">
                <input
                  value={groupEmail}
                  onChange={(e) => {
                    setGroupEmail(e.target.value);
                    setReport(null);
                  }}
                  placeholder="目标群组邮箱（域名群或 xxx@googlegroups.com）"
                  className={`${inputCls} h-8 text-xs font-mono`}
                />
                {freeGroups.length > 0 && (
                  <div className="flex flex-wrap gap-1">
                    {freeGroups.map((g) => (
                      <button
                        key={g.email}
                        type="button"
                        onClick={() => {
                          setGroupEmail(g.email);
                          setReport(null);
                        }}
                        className="rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 px-2 py-0.5 text-[10.5px] text-slate-600 dark:text-zinc-300 hover:border-blue-400"
                      >
                        {g.email}
                      </button>
                    ))}
                  </div>
                )}
                {groupEmail && !groupEmail.toLowerCase().endsWith('@googlegroups.com') && (
                  <select
                    value={orgGroupAdminId}
                    onChange={(e) => {
                      setOrgGroupAdminId(e.target.value);
                      setReport(null);
                    }}
                    className={`${selectCls} h-8 text-xs`}
                  >
                    <option value="">-- 选择域名群组管理员 --</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </select>
                )}
              </div>
            )}
          </div>

          {/* 阶段 3 */}
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2">
            <label className="flex items-center gap-2 font-semibold text-slate-800 dark:text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={deleteGcpSas}
                onChange={(e) => {
                  setDeleteGcpSas(e.target.checked);
                  setReport(null);
                }}
              />
              阶段 3 · 删除 GCP 云端 SA（保留项目）
            </label>
            <div className="text-[11px] text-slate-500 dark:text-zinc-400">
              仅永久删除所选的 {selectedSas.length} 个云端 Service Account，不影响 GCP 项目与其他 SA。
            </div>
            {deleteGcpSas && (
              <select
                value={gcpAccountId}
                onChange={(e) => {
                  setGcpAccountId(e.target.value);
                  setReport(null);
                }}
                className={`${selectCls} h-8 text-xs`}
              >
                <option value="">-- 选择带 cloud-platform 权限的 GCP 建号账号 --</option>
                {oauthAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.name} ({a.email})
                  </option>
                ))}
              </select>
            )}
          </div>

          {/* 阶段 4 */}
          <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2">
            <label className="flex items-center gap-2 font-semibold text-slate-800 dark:text-zinc-100 cursor-pointer">
              <input
                type="checkbox"
                checked={deleteLocalSas}
                onChange={(e) => {
                  setDeleteLocalSas(e.target.checked);
                  setReport(null);
                }}
              />
              阶段 4 · 删除本地 SA 并自动移出所有所属号池
            </label>
            <div className="text-[11px] text-slate-500 dark:text-zinc-400">
              同步删除本地凭证、角色缓存，并自动从所属号池移出避免悬空残留；仍自动保护网盘主账号/Watch 监听账号，且不删号池本身。
            </div>
          </div>
        </div>

        {/* 实时执行进度条 */}
        {busy === 'execute' && (
          <div className="rounded-lg border border-blue-200 dark:border-blue-900/70 bg-blue-50/70 dark:bg-blue-950/30 p-3 space-y-1.5">
            <div className="flex items-center justify-between text-blue-800 dark:text-blue-200">
              <span className="inline-flex items-center gap-1.5 font-medium">
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                {activeJob?.phase || '正在执行 SA 联动清理流...'}
              </span>
              {activeJob && activeJob.total && activeJob.total > 0 && (
                <span className="font-mono text-[11px] tabular-nums">
                  {activeJob.processed} / {activeJob.total}
                </span>
              )}
            </div>
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-200/70 dark:bg-blue-900/60">
              <div
                className="h-full bg-blue-600 transition-all"
                style={{
                  width:
                    activeJob && activeJob.total && activeJob.total > 0
                      ? `${Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))}%`
                      : '45%',
                }}
              />
            </div>
          </div>
        )}

        {/* 预览 / 执行结果报告 */}
        {report && (
          <div
            className={`rounded-lg border p-3 space-y-2 ${
              report.dry_run
                ? 'border-amber-200 dark:border-amber-900/70 bg-amber-50/50 dark:bg-amber-950/20'
                : 'border-emerald-200 dark:border-emerald-900/70 bg-emerald-50/60 dark:bg-emerald-950/25'
            }`}
          >
            <div className="flex flex-wrap items-center justify-between gap-2 font-semibold">
              <span className="inline-flex items-center gap-1.5">
                {report.dry_run ? (
                  <ShieldAlert className="h-4 w-4 text-amber-600" />
                ) : (
                  <CheckCircle2 className="h-4 w-4 text-emerald-600" />
                )}
                {report.dry_run ? '干跑预览结果（尚未改动任何云端或本地数据）' : '联动清理已执行完成'}
              </span>
              <span className="font-mono text-[11px] text-slate-500">
                耗时 {report.duration_ms} ms
              </span>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[11px]">
              <div className="rounded bg-white/80 dark:bg-zinc-900/80 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
                共享盘直加：
                <b>
                  {report.dry_run ? report.drive_matched : `${report.drive_revoked}/${report.drive_matched}`}
                </b>
              </div>
              <div className="rounded bg-white/80 dark:bg-zinc-900/80 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
                域名群成员：
                <b>
                  {report.dry_run
                    ? report.org_group_members_matched
                    : `${report.org_group_members_removed}/${report.org_group_members_matched}`}
                </b>
              </div>
              <div className="rounded bg-white/80 dark:bg-zinc-900/80 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
                GCP 云端 SA：
                <b>
                  {report.dry_run
                    ? report.gcp_sas_matched
                    : `${report.gcp_sas_deleted}/${report.gcp_sas_matched}`}
                </b>
              </div>
              <div className="rounded bg-white/80 dark:bg-zinc-900/80 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
                本地 SA + 号池移出：
                <b>
                  {report.dry_run
                    ? report.local_sas_matched
                    : `${report.local_sas_deleted}/${report.local_sas_matched}`}
                </b>
              </div>
            </div>

            {report.is_free_google_group && report.free_group_manage_url && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-blue-200 dark:border-blue-800 bg-blue-50/70 dark:bg-blue-950/30 px-2.5 py-2 text-[11px] text-blue-800 dark:text-blue-200">
                <span>
                  免费群组 <b>{report.org_group_email}</b> 需在 Google Groups 网页手动移出所选 SA（已自动保留群组本身不动）：
                </span>
                <a
                  href={report.free_group_manage_url}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-1 rounded bg-blue-600 px-2 py-1 text-white hover:bg-blue-700"
                >
                  <ExternalLink className="h-3 w-3" /> 打开该群成员页
                </a>
              </div>
            )}

            <div className="space-y-1 text-[11px] text-slate-600 dark:text-zinc-300">
              {report.steps.map((s, idx) => (
                <div key={idx} className={s.ok ? '' : 'text-red-600 dark:text-red-400'}>
                  • {s.message}
                </div>
              ))}
              {report.errors.map((err, idx) => (
                <div key={`e-${idx}`} className="text-red-600 dark:text-red-400">
                  ✗ {err}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </Modal>
  );
}
