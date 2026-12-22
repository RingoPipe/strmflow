import { memo, useEffect, useId, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import type { CircuitBreakerMeta, PendingApprovalBatch } from '../../types';
import { tasksApi } from '../../api/tasks';
import { getErrorMessage } from '../../utils/error';
import {
  getActiveJobsSessionEpoch,
  isTrackedJobPending,
  trackStartedJob,
  useActiveJobsState,
} from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import {
  DisclosureButton,
  Modal,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';

interface DeleteApprovalsModalProps {
  open: boolean;
  approvals: PendingApprovalBatch[];
  onClose: () => void;
  onRefreshApprovals: () => Promise<void>;
  onTriggerJobPoll?: () => void;
}

function formatByteSize(bytes: number): string {
  const safe = Math.max(0, bytes || 0);
  const mb = safe / (1024 * 1024);
  if (mb >= 1024) {
    return `${(mb / 1024).toFixed(2)} GB`;
  }
  if (mb >= 1) {
    return `${mb.toFixed(1)} MB`;
  }
  const kb = safe / 1024;
  return kb >= 1 ? `${kb.toFixed(0)} KB` : `${safe} B`;
}

function formatBreakerDisplay(meta: CircuitBreakerMeta): {
  badge: string;
  metrics: string[];
} | null {
  if (meta.rule !== 'count' && meta.rule !== 'ratio' && meta.rule !== 'wipeout') {
    return null;
  }
  const effective = meta.current_net_deletes + meta.recent_net_deletes;
  const hasWindow = meta.recent_net_deletes > 0 && meta.window_minutes > 0;
  const badge =
    meta.rule === 'wipeout'
      ? '清空保护'
      : meta.rule === 'ratio'
        ? hasWindow
          ? `${meta.window_minutes}m 比例超限`
          : '比例超限'
        : hasWindow
          ? `${meta.window_minutes}m 窗口超限`
          : '数量超限';

  if (meta.rule === 'wipeout') {
    const metrics = [
      hasWindow
        ? `${meta.window_minutes}m 累计 ${effective} / ${meta.total_existing_strms}`
        : `拟清空 ${effective} / ${meta.total_existing_strms}`,
    ];
    if (hasWindow) {
      metrics.push(`本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`);
    }
    return { badge, metrics };
  }

  if (meta.rule === 'ratio') {
    if (meta.total_existing_strms <= 0) {
      return null;
    }
    const pct = ((effective / meta.total_existing_strms) * 100).toFixed(1);
    const limitPct = Math.round(meta.threshold_ratio * 100);
    const primary = hasWindow
      ? `${meta.window_minutes}m 累计 ${effective} / ${meta.total_existing_strms} (${pct}% > ${limitPct}%)`
      : `净删 ${effective} / ${meta.total_existing_strms} (${pct}% > ${limitPct}%)`;
    const metrics = hasWindow
      ? [primary, `本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`]
      : [primary];
    return { badge, metrics };
  }

  const primary = hasWindow
    ? `${meta.window_minutes}m 累计 ${effective} / ${meta.threshold_count}`
    : `净删 ${effective} / ${meta.threshold_count}`;
  const metrics = hasWindow
    ? [primary, `本次待删 ${meta.current_net_deletes}`, `前序已删 ${meta.recent_net_deletes}`]
    : [primary];
  return { badge, metrics };
}

function formatPendingPathsSummary(folderCount: number, fileCount: number): string {
  if (folderCount > 0 && fileCount > 0) {
    return `本次待删路径 (${folderCount} 目录 · ${fileCount} 文件)`;
  }
  if (folderCount > 0) {
    return `本次待删路径 (${folderCount} 目录)`;
  }
  return `本次待删路径 (${fileCount})`;
}

const PATH_PAGE_SIZE = 100;

function PendingDeletePathsDisclosure({
  summaryLabel,
  allPaths,
}: {
  summaryLabel: string;
  allPaths: string[];
}) {
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState('');
  const [visibleLimit, setVisibleLimit] = useState(PATH_PAGE_SIZE);
  const panelId = useId();

  const normalizedQuery = query.trim().toLowerCase();
  const filteredPaths = useMemo(
    () =>
      normalizedQuery
        ? allPaths.filter((p) => p.toLowerCase().includes(normalizedQuery))
        : allPaths,
    [allPaths, normalizedQuery]
  );
  const visiblePaths = filteredPaths.slice(0, visibleLimit);
  const remainingCount = Math.max(0, filteredPaths.length - visiblePaths.length);

  return (
    <div className="text-[11px] text-ink-muted">
      <DisclosureButton
        expanded={expanded}
        controlsId={panelId}
        onClick={() => setExpanded((prev) => !prev)}
        className="inline-flex items-center gap-1 cursor-pointer hover:text-ink-primary transition-colors"
      >
        {expanded ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        )}
        <span className="tabular-nums">{summaryLabel}</span>
      </DisclosureButton>
      {expanded && (
        <div
          id={panelId}
          className="mt-1.5 rounded border border-border-default bg-surface-canvas overflow-hidden"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 border-b border-border-subtle bg-surface-subtle/60">
            <input
              type="search"
              aria-label="筛选待删路径"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setVisibleLimit(PATH_PAGE_SIZE);
              }}
              placeholder="按关键词搜索路径..."
              className={`${inputCls} max-w-xs py-1 text-[11px] font-mono`}
            />
            <span className="font-mono tabular-nums text-[11px] text-ink-muted">
              已显示 {visiblePaths.length} / {filteredPaths.length}
              {normalizedQuery ? `（总计 ${allPaths.length}）` : ''}
            </span>
          </div>
          <div className="max-h-44 overflow-y-auto p-2 font-mono text-[11px] space-y-0.5 text-ink-secondary">
            {visiblePaths.length === 0 ? (
              <div className="py-3 text-center text-ink-muted">未找到匹配的待删路径</div>
            ) : (
              visiblePaths.map((p, idx) => (
                <div key={idx} className="break-all">
                  {p}
                </div>
              ))
            )}
          </div>
          {remainingCount > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 border-t border-border-subtle bg-surface-subtle/40">
              <span className="tabular-nums text-[11px] text-ink-muted">
                剩余 {remainingCount} 项未展开
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setVisibleLimit((prev) => prev + PATH_PAGE_SIZE)}
                  className={btnSecondaryCls}
                >
                  再显示 100 条
                </button>
                <button
                  type="button"
                  onClick={() => setVisibleLimit(filteredPaths.length)}
                  className={btnSecondaryCls}
                >
                  显示全部
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export const DeleteApprovalsModal = memo(function DeleteApprovalsModal({
  open,
  approvals,
  onClose,
  onRefreshApprovals,
  onTriggerJobPoll,
}: DeleteApprovalsModalProps) {
  const [approvalBusyId, setApprovalBusyId] = useState('');
  const [runningJobByBatch, setRunningJobByBatch] = useState<Record<string, string>>({});
  const [selectedByBatch, setSelectedByBatch] = useState<Record<string, Record<string, boolean>>>(
    {}
  );
  const { activeJobs, jobsFetchedAt } = useActiveJobsState();
  const mountedRef = useRef(true);
  const isActiveSession = (sessionEpoch: number) =>
    mountedRef.current && getActiveJobsSessionEpoch() === sessionEpoch;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setRunningJobByBatch((prev) => {
      const entries = Object.entries(prev);
      if (entries.length === 0) {
        return prev;
      }
      const approvalIds = new Set(approvals.map((b) => b.id));
      const activeJobIds = new Set(activeJobs.map((j) => j.id));
      let changed = false;
      const next: Record<string, string> = {};
      for (const [batchId, jobId] of entries) {
        const stillInList = approvalIds.has(batchId);
        const stillActive = activeJobIds.has(jobId) || isTrackedJobPending(jobId);
        if (stillInList && stillActive) {
          next[batchId] = jobId;
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [activeJobs, jobsFetchedAt, approvals]);

  const runningBatchIds = useMemo(() => {
    const set = new Set<string>();
    for (const b of approvals) {
      const trackedJobId = runningJobByBatch[b.id];
      const hasMatchingActiveJob = activeJobs.some(
        (j) =>
          j.kind === 'approval_execute' &&
          (j.id === trackedJobId || (Boolean(b.task_id) && j.target_id === b.task_id))
      );
      if (trackedJobId || hasMatchingActiveJob) {
        set.add(b.id);
      }
    }
    return set;
  }, [approvals, activeJobs, runningJobByBatch]);

  const hasAnyRunningApproval = runningBatchIds.size > 0;

  const hasOversized = useMemo(
    () => approvals.some((b) => b.kind === 'oversized_meta'),
    [approvals]
  );
  const hasDelete = useMemo(() => approvals.some((b) => b.kind !== 'oversized_meta'), [approvals]);

  const modalTitle =
    hasOversized && hasDelete
      ? `待办审批 (${approvals.length})`
      : hasOversized
        ? `超大元数据待办 (${approvals.length})`
        : `防炸库熔断 · 待确认删除 (${approvals.length})`;

  const toggleItem = (batchId: string, itemKey: string) => {
    setSelectedByBatch((prev) => {
      const cur = prev[batchId] ?? {};
      return {
        ...prev,
        [batchId]: {
          ...cur,
          [itemKey]: !cur[itemKey],
        },
      };
    });
  };

  const setBatchAll = (batchId: string, keys: string[], checked: boolean) => {
    setSelectedByBatch((prev) => {
      const nextMap: Record<string, boolean> = {};
      for (const k of keys) {
        nextMap[k] = checked;
      }
      return { ...prev, [batchId]: nextMap };
    });
  };

  return (
    <Modal
      open={open}
      title={modalTitle}
      widthCls="max-w-3xl"
      onClose={() => !approvalBusyId && onClose()}
      footer={
        <div className="flex flex-wrap w-full items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            {hasOversized
              ? '超大元数据支持逐项勾选流式拉取、全部忽略（不再重复提醒）或直接关闭该任务提醒。'
              : '仅在净删除量触发保护阈值时挂起；确认无误可放行，误报可直接忽略。'}
          </span>
          <div className="flex items-center gap-2">
            {approvals.length > 1 && (
              <button
                type="button"
                disabled={Boolean(approvalBusyId) || hasAnyRunningApproval}
                onClick={async () => {
                  const sessionEpoch = getActiveJobsSessionEpoch();
                  let rejectedCount = 0;
                  setApprovalBusyId('__all__');
                  try {
                    for (const b of approvals) {
                      if (!isActiveSession(sessionEpoch)) {
                        return;
                      }
                      await tasksApi.rejectBatch(b.id);
                      rejectedCount += 1;
                    }
                    if (!isActiveSession(sessionEpoch)) {
                      return;
                    }
                    notify('info', `已忽略全部 ${approvals.length} 条待办批次`);
                    onClose();
                    await onRefreshApprovals();
                  } catch (e: unknown) {
                    if (!isActiveSession(sessionEpoch)) {
                      return;
                    }
                    notify('error', getErrorMessage(e));
                    if (rejectedCount > 0) {
                      await onRefreshApprovals();
                    }
                  } finally {
                    if (mountedRef.current) {
                      setApprovalBusyId('');
                    }
                  }
                }}
                className={btnDangerCls}
              >
                全部忽略
              </button>
            )}
            <button
              type="button"
              disabled={Boolean(approvalBusyId)}
              onClick={onClose}
              className={btnSecondaryCls}
            >
              关闭
            </button>
          </div>
        </div>
      }
    >
      {approvals.length === 0 ? (
        <div className="py-8 text-center text-xs text-ink-muted">暂无待处理的审批批次</div>
      ) : (
        <div className="space-y-3 sf-max-h-62vh overflow-y-auto">
          {approvals.map((b) => {
            const batchRunning = runningBatchIds.has(b.id);
            const batchLocked = Boolean(approvalBusyId) || batchRunning;
            if (b.kind === 'oversized_meta') {
              const items = b.oversized_meta_items || [];
              const selMap = selectedByBatch[b.id] ?? {};
              const selectedKeys = items
                .filter((it) => Boolean(selMap[it.item_key]))
                .map((it) => it.item_key);
              const allSelected = items.length > 0 && selectedKeys.length === items.length;
              const selectedBytes = items
                .filter((it) => Boolean(selMap[it.item_key]))
                .reduce((acc, it) => acc + Math.max(0, it.file_size), 0);

              return (
                <div
                  key={b.id}
                  className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/70 p-3 space-y-2.5"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                          超大元数据
                        </span>
                        <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                          {b.task_name}
                        </span>
                        {batchRunning && (
                          <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                            后台执行中
                          </span>
                        )}
                      </div>
                      <div className="mt-1 text-xs text-amber-700 dark:text-amber-300">
                        {b.reason}
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        disabled={batchLocked || selectedKeys.length === 0}
                        onClick={async () => {
                          const sessionEpoch = getActiveJobsSessionEpoch();
                          setApprovalBusyId(b.id);
                          try {
                            const rep = await tasksApi.startApproveBatch(b.id, selectedKeys);
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            setSelectedByBatch((prev) => {
                              if (!(b.id in prev)) return prev;
                              const next = { ...prev };
                              delete next[b.id];
                              return next;
                            });
                            if (rep.started && rep.job_id) {
                              trackStartedJob({
                                id: rep.job_id,
                                kind: 'approval_execute',
                                targetName: b.task_name,
                                actionLabel: '放行拉取超大元数据',
                              });
                              setRunningJobByBatch((prev) => ({ ...prev, [b.id]: rep.job_id }));
                            }
                            notify(
                              'info',
                              rep.message ||
                                `已提交后台流式拉取 ${selectedKeys.length} 个超大元数据，可在顶部任务栏查看实时进度`
                            );
                            onTriggerJobPoll?.();
                          } catch (e: unknown) {
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            notify('error', getErrorMessage(e));
                          } finally {
                            if (mountedRef.current) {
                              setApprovalBusyId('');
                            }
                          }
                        }}
                        className={btnPrimaryCls}
                      >
                        {approvalBusyId === b.id
                          ? '提交中...'
                          : batchRunning
                            ? '后台执行中...'
                            : `拉取所选 (${selectedKeys.length})`}
                      </button>
                      <button
                        type="button"
                        disabled={batchLocked}
                        onClick={async () => {
                          const sessionEpoch = getActiveJobsSessionEpoch();
                          setApprovalBusyId(b.id);
                          try {
                            await tasksApi.rejectBatch(b.id);
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            notify('info', '已全部忽略（后续不再对这些文件重复提醒）');
                            await onRefreshApprovals();
                          } catch (e: unknown) {
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            notify('error', getErrorMessage(e));
                          } finally {
                            if (mountedRef.current) {
                              setApprovalBusyId('');
                            }
                          }
                        }}
                        className={btnSecondaryCls}
                      >
                        全部忽略
                      </button>
                      <button
                        type="button"
                        disabled={batchLocked}
                        onClick={async () => {
                          const sessionEpoch = getActiveJobsSessionEpoch();
                          setApprovalBusyId(b.id);
                          try {
                            await tasksApi.rejectBatch(b.id, { mute: true });
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            notify('info', `已忽略并关闭任务「${b.task_name}」的超大元数据提醒`);
                            await onRefreshApprovals();
                          } catch (e: unknown) {
                            if (!isActiveSession(sessionEpoch)) {
                              return;
                            }
                            notify('error', getErrorMessage(e));
                          } finally {
                            if (mountedRef.current) {
                              setApprovalBusyId('');
                            }
                          }
                        }}
                        className={btnDangerCls}
                      >
                        不再提醒
                      </button>
                    </div>
                  </div>

                  {items.length > 0 && (
                    <div className="rounded border border-slate-200 dark:border-zinc-800 bg-white dark:bg-surface-canvas overflow-hidden">
                      <div className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 border-b border-slate-200 dark:border-zinc-800 bg-surface-subtle/60 text-[11px]">
                        <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-ink-secondary">
                          <input
                            type="checkbox"
                            disabled={batchLocked}
                            checked={allSelected}
                            onChange={(e) =>
                              setBatchAll(
                                b.id,
                                items.map((i) => i.item_key),
                                e.target.checked
                              )
                            }
                            className="h-3.5 w-3.5 rounded border-slate-300 dark:border-zinc-700 accent-emerald-600"
                          />
                          <span>
                            {allSelected ? '取消全选' : '全选'} ({items.length} 项)
                          </span>
                        </label>
                        {selectedKeys.length > 0 && (
                          <span className="font-mono text-ink-muted">
                            已选 {selectedKeys.length} 项 · {formatByteSize(selectedBytes)}
                          </span>
                        )}
                      </div>
                      <div className="max-h-48 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
                        {items.map((item) => {
                          const checked = Boolean(selMap[item.item_key]);
                          return (
                            <label
                              key={item.item_key}
                              className="flex items-center justify-between gap-2 px-2.5 py-1.5 text-[11px] cursor-pointer hover:bg-surface-subtle/50"
                            >
                              <span className="flex items-center gap-2 min-w-0">
                                <input
                                  type="checkbox"
                                  disabled={batchLocked}
                                  checked={checked}
                                  onChange={() => toggleItem(b.id, item.item_key)}
                                  className="h-3.5 w-3.5 shrink-0 rounded border-slate-300 dark:border-zinc-700 accent-emerald-600"
                                />
                                <span
                                  className="font-mono text-slate-700 dark:text-zinc-200 truncate"
                                  title={item.rel_path}
                                >
                                  {item.rel_path}
                                </span>
                              </span>
                              <span className="shrink-0 font-mono text-amber-700 dark:text-amber-300 tabular-nums">
                                {formatByteSize(item.file_size)}
                              </span>
                            </label>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </div>
              );
            }

            const folderCount = b.delete_folder_paths.length;
            const fileCount = b.delete_strm_paths.length + (b.delete_meta_paths?.length ?? 0);
            const allPaths = [
              ...b.delete_folder_paths.map((p) => `[目录] ${p}`),
              ...b.delete_strm_paths.map((p) => `[STRM] ${p}`),
              ...(b.delete_meta_paths ?? []).map((p) => `[元数据] ${p}`),
            ];
            const breakerDisplay = b.breaker_meta ? formatBreakerDisplay(b.breaker_meta) : null;
            const isEmbyWebhook =
              b.breaker_meta?.source === 'emby_webhook' || b.reason.startsWith('Emby Webhook');
            return (
              <div
                key={b.id}
                className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/70 p-3 space-y-2"
              >
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      {hasOversized && (
                        <span className="inline-flex items-center rounded border border-border-danger bg-surface-danger px-1.5 py-0.5 text-[10px] font-medium text-ink-danger">
                          熔断删除
                        </span>
                      )}
                      <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                        {b.task_name}
                      </span>
                      {isEmbyWebhook && (
                        <span className="inline-flex items-center rounded border border-border-info bg-surface-info px-1.5 py-0.5 text-[10px] font-medium text-ink-info">
                          Emby Webhook
                        </span>
                      )}
                      {breakerDisplay && (
                        <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                          {breakerDisplay.badge}
                        </span>
                      )}
                    </div>
                    {breakerDisplay ? (
                      <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 font-mono text-xs tabular-nums text-amber-700 dark:text-amber-300">
                        {breakerDisplay.metrics.map((seg, idx) => (
                          <span key={seg} className="inline-flex items-center gap-2">
                            {idx > 0 && (
                              <span aria-hidden="true" className="text-ink-subtle">
                                ·
                              </span>
                            )}
                            <span>{seg}</span>
                          </span>
                        ))}
                      </div>
                    ) : (
                      <div className="mt-0.5 text-xs text-amber-700 dark:text-amber-300">
                        {b.reason}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      disabled={batchLocked}
                      onClick={async () => {
                        const sessionEpoch = getActiveJobsSessionEpoch();
                        setApprovalBusyId(b.id);
                        try {
                          const rep = await tasksApi.approveBatch(b.id);
                          if (!isActiveSession(sessionEpoch)) {
                            return;
                          }
                          const metaDeleted = rep.meta_deleted_or_gc ?? 0;
                          notify(
                            'success',
                            metaDeleted > 0
                              ? `已放行删除 ${rep.strm_deleted} 个 STRM、${metaDeleted} 个元数据`
                              : `已放行删除 ${rep.strm_deleted} 个 STRM`
                          );
                          await onRefreshApprovals();
                        } catch (e: unknown) {
                          if (!isActiveSession(sessionEpoch)) {
                            return;
                          }
                          notify('error', getErrorMessage(e));
                        } finally {
                          if (mountedRef.current) {
                            setApprovalBusyId('');
                          }
                        }
                      }}
                      className={btnPrimaryCls}
                    >
                      {approvalBusyId === b.id
                        ? '执行中...'
                        : batchRunning
                          ? '后台执行中...'
                          : '放行执行'}
                    </button>
                    <button
                      type="button"
                      disabled={batchLocked}
                      onClick={async () => {
                        const sessionEpoch = getActiveJobsSessionEpoch();
                        setApprovalBusyId(b.id);
                        try {
                          await tasksApi.rejectBatch(b.id);
                          if (!isActiveSession(sessionEpoch)) {
                            return;
                          }
                          notify('info', '已忽略该批次');
                          await onRefreshApprovals();
                        } catch (e: unknown) {
                          if (!isActiveSession(sessionEpoch)) {
                            return;
                          }
                          notify('error', getErrorMessage(e));
                        } finally {
                          if (mountedRef.current) {
                            setApprovalBusyId('');
                          }
                        }
                      }}
                      className={btnDangerCls}
                    >
                      忽略
                    </button>
                  </div>
                </div>
                {allPaths.length > 0 && (
                  <PendingDeletePathsDisclosure
                    summaryLabel={formatPendingPathsSummary(folderCount, fileCount)}
                    allPaths={allPaths}
                  />
                )}
              </div>
            );
          })}
        </div>
      )}
    </Modal>
  );
});
