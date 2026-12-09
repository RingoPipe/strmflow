import { useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import type {
  AccountAuditResp,
  AccountPool,
  ActiveJob,
  CleanupInvalidAccountsResp,
  DriveRecord,
  GoogleAccount,
} from '../types';
import { api } from '../api';
import {
  Modal,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from './UiPrimitives';
import { SaCleanupFlow } from './accounts/SaCleanupFlow';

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
  const confirmDialog = useConfirm();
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
      !(await confirmDialog({
        title: '清理无效账号',
        message: `确认${actionText}？${hasDangling ? `（同步清理 ${audit?.dangling_account_ids.length} 条悬空引用）` : ''}`,
        confirmLabel: '确认执行',
      }))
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
              <div className="flex items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-slate-700 dark:text-zinc-200">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                <span>
                  检测到 <b>{audit.dangling_account_ids.length}</b> 条号池悬空账号引用（指向已被删除的账号 ID），点击右下角清理按钮将一并自动修剪。
                </span>
              </div>
            )}

            {cleanRes && (
              <div className="flex flex-wrap items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-slate-700 dark:text-zinc-200">
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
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
  activeJobs = [],
  onTriggerJobPoll,
  onClose,
  onCleaned,
  notify,
}: {
  selectedSas: GoogleAccount[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onClose: () => void;
  onCleaned: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  return (
    <SaCleanupFlow
      targetMode="direct_sas"
      selectedSas={selectedSas}
      accounts={accounts}
      pools={pools}
      drives={drives}
      activeJobs={activeJobs}
      onTriggerJobPoll={onTriggerJobPoll}
      onCleaned={onCleaned}
      notify={notify}
      renderLayout={({ content, busy, report, handlePreview, handleExecute }) => (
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
          {content}
        </Modal>
      )}
    />
  );
}
