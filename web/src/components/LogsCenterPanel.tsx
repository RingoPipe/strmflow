import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  ArrowDownToLine,
  ArrowDownUp,
  Clock,
  Copy,
  Download,
  Eraser,
  ExternalLink,
  Film,
  Filter,
  FolderMinus,
  FolderPlus,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import type {
  DashboardMediaResp,
  MediaActivityRecord,
  SyncExecutionStats,
} from '../types';
import { api } from '../api';
import { getErrorMessage } from '../utils/error';
import { copyToClipboard } from '../utils/clipboard';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../utils/virtualizer';
import {
  clearSseLogs,
  getSseLogArrivalCount,
  useSseLogArrivalCount,
  useSseLogs,
  type DisplayLogEvent,
} from '../stores/sseLogStore';
import {
  FilterSelect,
  Modal,
  Panel,
  SearchField,
  TabPanel,
  Toolbar,
  UnderlineTabs,
  btnGhostCls,
  btnSecondaryCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from './UiPrimitives';

function hasEffectiveChanges(st: SyncExecutionStats): boolean {
  return (
    st.strm_created > 0 ||
    st.strm_updated > 0 ||
    st.strm_deleted > 0 ||
    st.folders_fast_deleted > 0 ||
    st.meta_downloaded > 0 ||
    st.meta_uploaded > 0 ||
    st.meta_deleted_or_gc > 0 ||
    st.duplicate_siblings_spared > 0 ||
    st.wash_upgrades_refreshed > 0 ||
    st.circuit_breaker_triggered ||
    (st.errors?.length ?? 0) > 0
  );
}

function modeBadge(mode: string, dryRun?: boolean) {
  const map: Record<string, { label: string; cls: string }> = {
    RealtimeWebhook: {
      label: 'GD 实时推送',
      cls: 'bg-emerald-50 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400 border-emerald-200/70 dark:border-emerald-900',
    },
    ScheduledIncremental: {
      label: '定时增量',
      cls: 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700',
    },
    WebhookFallbackPoll: {
      label: '定时轮询',
      cls: 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700',
    },
    full_tree: {
      label: '目录树全量',
      cls: 'bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-400 border-blue-200/70 dark:border-blue-900',
    },
    full_local: {
      label: '本地全量',
      cls: 'bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-400 border-indigo-200/70 dark:border-indigo-900',
    },
    delete_approved: {
      label: '熔断放行',
      cls: 'bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300 border-amber-200/70 dark:border-amber-900',
    },
  };
  const info = map[mode] || {
    label: mode,
    cls: 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700',
  };
  return (
    <span className="inline-flex items-center gap-1.5">
      <span className={`rounded-md border px-2 py-0.5 text-[11.5px] font-medium whitespace-nowrap ${info.cls}`}>
        {info.label}
      </span>
      {dryRun && (
        <span className="rounded-md bg-amber-100 dark:bg-amber-950 px-1.5 py-0.5 text-[11px] text-amber-700 dark:text-amber-300">
          演练
        </span>
      )}
    </span>
  );
}

function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(2)} s`;
  return `${ms} ms`;
}

function formatCompactTime(ts: string): { main: string; rel: string } {
  try {
    const d = new Date(ts);
    const pad = (n: number) => String(n).padStart(2, '0');
    const main = `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(
      d.getMinutes(),
    )}:${pad(d.getSeconds())}`;
    const diff = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
    const rel =
      diff < 60
        ? '刚刚'
        : diff < 3600
        ? `${Math.floor(diff / 60)} 分钟前`
        : diff < 86400
        ? `${Math.floor(diff / 3600)} 小时前`
        : `${Math.floor(diff / 86400)} 天前`;
    return { main, rel };
  } catch {
    return { main: ts, rel: '' };
  }
}

function cleanActionPreview(act: string): string {
  return act
    .replace(/^\[[+-]STRM\]\s*/i, '')
    .replace(/^\[-目录\]\s*/i, '')
    .replace(/^\[同名保护\]\s*/i, '')
    .trim();
}

function formatPlainLogLine(log: DisplayLogEvent): string {
  return `${log.formattedTime} [${log.level}] [${log.scope}] ${log.message}`;
}

function logLevelBadgeClass(level: string): string {
  switch (level.toUpperCase()) {
    case 'ERROR':
      return 'bg-rose-500/15 text-rose-400';
    case 'WARN':
      return 'bg-amber-500/15 text-amber-400';
    case 'SUCCESS':
      return 'bg-emerald-500/15 text-emerald-400';
    default:
      return 'bg-sky-500/15 text-sky-400';
  }
}

function LiveLogsView({
  notify,
}: {
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const confirm = useConfirm();
  const logs = useSseLogs();
  const arrivalCount = useSseLogArrivalCount();
  const [level, setLevel] = useState('ALL');
  const [kw, setKw] = useState('');
  const [newestFirst, setNewestFirst] = useState(true);
  const [autoScrollLock, setAutoScrollLock] = useState(false);
  const [paused, setPaused] = useState(false);
  const [pausedAtCount, setPausedAtCount] = useState(arrivalCount);
  const [frozen, setFrozen] = useState<DisplayLogEvent[]>(logs);
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const programmaticScrollRef = useRef(false);
  const programmaticScrollRafRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (
        programmaticScrollRafRef.current !== null &&
        typeof cancelAnimationFrame === 'function'
      ) {
        cancelAnimationFrame(programmaticScrollRafRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!paused) setFrozen(logs);
  }, [logs, paused]);

  const pausedDelta = paused ? Math.max(0, arrivalCount - pausedAtCount) : 0;

  const filteredLogs = useMemo(() => {
    const q = kw.trim().toLowerCase();
    const arr = frozen.filter((l) => {
      if (level !== 'ALL' && l.level.toUpperCase() !== level) return false;
      if (
        q &&
        !l.message.toLowerCase().includes(q) &&
        !l.scope.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
    return newestFirst ? [...arr].reverse() : arr;
  }, [frozen, level, kw, newestFirst]);

  const rowVirtualizer = useVirtualizer({
    count: filteredLogs.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 26,
    overscan: 12,
    initialRect: DEFAULT_VIRTUAL_INITIAL_RECT,
    observeElementRect: observeVirtualElementRect,
    measureElement: measureVirtualElement,
    getItemKey: (index) => filteredLogs[index]?.id ?? index,
  });

  const scrollToBottom = useCallback(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    programmaticScrollRef.current = true;
    if (
      programmaticScrollRafRef.current !== null &&
      typeof cancelAnimationFrame === 'function'
    ) {
      cancelAnimationFrame(programmaticScrollRafRef.current);
      programmaticScrollRafRef.current = null;
    }
    if (filteredLogs.length > 0) {
      rowVirtualizer.scrollToIndex(filteredLogs.length - 1, { align: 'end' });
    }
    el.scrollTop = el.scrollHeight;
    if (typeof requestAnimationFrame === 'function') {
      programmaticScrollRafRef.current = requestAnimationFrame(() => {
        programmaticScrollRafRef.current = null;
        const currentEl = scrollContainerRef.current;
        if (currentEl) {
          currentEl.scrollTop = currentEl.scrollHeight;
        }
        programmaticScrollRef.current = false;
      });
    } else {
      programmaticScrollRef.current = false;
    }
  }, [filteredLogs.length, rowVirtualizer]);

  useEffect(() => {
    if (!newestFirst && autoScrollLock && !paused && filteredLogs.length > 0) {
      scrollToBottom();
    }
  }, [newestFirst, autoScrollLock, paused, filteredLogs, scrollToBottom]);

  const handleScroll = useCallback(() => {
    if (newestFirst || !autoScrollLock || programmaticScrollRef.current) return;
    const el = scrollContainerRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (distanceFromBottom > 32) {
      setAutoScrollLock(false);
    }
  }, [newestFirst, autoScrollLock]);

  const handleToggleSortOrder = () => {
    setNewestFirst((prev) => {
      const next = !prev;
      setAutoScrollLock(!next);
      return next;
    });
  };

  const handleToggleAutoScrollLock = () => {
    setAutoScrollLock((prev) => {
      const next = !prev;
      if (next) {
        scrollToBottom();
      }
      return next;
    });
  };

  const handleTogglePause = () => {
    setPaused((prev) => {
      if (!prev) {
        setPausedAtCount(arrivalCount);
        return true;
      }
      setFrozen(logs);
      return false;
    });
  };

  const handleCopyVisible = async () => {
    if (filteredLogs.length === 0) {
      notify('info', '当前无可复制的日志');
      return;
    }
    const text = filteredLogs.map(formatPlainLogLine).join('\n');
    const ok = await copyToClipboard(text);
    if (ok) {
      notify('success', `已复制 ${filteredLogs.length} 条日志`);
    } else {
      notify('error', '复制日志失败');
    }
  };

  const handleExportLogs = () => {
    if (filteredLogs.length === 0) {
      notify('info', '当前无可导出的日志');
      return;
    }
    try {
      const content = filteredLogs.map(formatPlainLogLine).join('\n');
      const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const now = new Date();
      const pad = (n: number) => String(n).padStart(2, '0');
      const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(
        now.getHours()
      )}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
      const link = document.createElement('a');
      link.href = url;
      link.download = `strmflow-logs-${stamp}.log`;
      document.body.appendChild(link);
      link.click();
      document.body.removeChild(link);
      URL.revokeObjectURL(url);
      notify('success', `已导出 ${filteredLogs.length} 条日志`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '导出日志失败'));
    }
  };

  const handleClearBuffer = async () => {
    const ok = await confirm({
      title: '清空运行日志缓冲',
      message: '确认清空当前内存中的实时运行日志缓冲吗？此操作不会删除磁盘日志文件。',
      confirmLabel: '确认清空',
      cancelLabel: '取消',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.clearMemLogs();
      clearSseLogs();
      setFrozen([]);
      setPausedAtCount(getSseLogArrivalCount());
      notify('success', '已清空运行日志缓冲');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清空运行日志失败'));
    }
  };

  const virtualItems = rowVirtualizer.getVirtualItems();

  return (
    <div className="space-y-3">
      <Toolbar
        title="运行日志"
        count={filteredLogs.length}
        left={
          <div className="flex flex-wrap items-center gap-2">
            <FilterSelect
              label="按日志级别筛选"
              value={level}
              onChange={(e) => setLevel(e.target.value)}
              className={`${selectInlineCls} w-28`}
            >
              <option value="ALL">全部级别</option>
              <option value="INFO">INFO</option>
              <option value="SUCCESS">SUCCESS</option>
              <option value="WARN">WARN</option>
              <option value="ERROR">ERROR</option>
            </FilterSelect>
            <SearchField
              value={kw}
              onChange={setKw}
              label="筛选模块或关键字"
              placeholder="筛选模块或关键字..."
              className="w-56"
            />
          </div>
        }
        right={
          <>
            <button
              type="button"
              onClick={handleToggleSortOrder}
              className={btnSecondaryCls}
            >
              <ArrowDownUp className="h-3.5 w-3.5" />
              {newestFirst ? '最新在前' : '最早在前'}
            </button>
            {!newestFirst && (
              <button
                type="button"
                aria-pressed={autoScrollLock}
                onClick={handleToggleAutoScrollLock}
                className={
                  autoScrollLock
                    ? 'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-blue-300/80 dark:border-blue-800/80 bg-blue-50 dark:bg-blue-950/60 hover:bg-blue-100/80 dark:hover:bg-blue-950/80 px-3.5 text-[13px] leading-none font-semibold text-blue-700 dark:text-blue-300 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-150 shrink-0'
                    : btnSecondaryCls
                }
              >
                <ArrowDownToLine className="h-3.5 w-3.5" />
                锁定滚动
              </button>
            )}
            <button
              type="button"
              onClick={handleTogglePause}
              className={
                paused
                  ? 'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-amber-300/80 dark:border-amber-800/80 bg-amber-50 dark:bg-amber-950/50 hover:bg-amber-100/80 dark:hover:bg-amber-950/75 px-3.5 text-[13px] leading-none font-medium text-amber-800 dark:text-amber-300 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/40 transition-all duration-150 shrink-0'
                  : btnSecondaryCls
              }
            >
              {paused ? (
                <>
                  <Play className="h-3.5 w-3.5" />
                  <span>继续</span>
                  {pausedDelta > 0 && (
                    <span className="rounded-md bg-amber-200/85 dark:bg-amber-900/80 px-1.5 py-0.5 font-mono text-[11px] leading-none text-amber-900 dark:text-amber-200 tabular-nums">
                      +{pausedDelta}
                    </span>
                  )}
                </>
              ) : (
                <>
                  <Pause className="h-3.5 w-3.5" />
                  <span>暂停</span>
                </>
              )}
            </button>
            <button
              type="button"
              disabled={filteredLogs.length === 0}
              onClick={() => void handleCopyVisible()}
              className={btnSecondaryCls}
            >
              <Copy className="h-3.5 w-3.5" />
              复制
            </button>
            <button
              type="button"
              disabled={filteredLogs.length === 0}
              onClick={handleExportLogs}
              className={btnSecondaryCls}
            >
              <Download className="h-3.5 w-3.5" />
              导出 .log
            </button>
            <button
              type="button"
              onClick={() => void handleClearBuffer()}
              className="inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-red-200/80 dark:border-red-900/60 bg-red-50/60 dark:bg-red-950/30 hover:bg-red-100/90 hover:border-red-300/80 dark:hover:bg-red-950/75 dark:hover:border-red-800/80 active:scale-[0.98] px-3.5 text-[13px] leading-none font-medium text-red-600 dark:text-red-400 shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500/40 transition-all duration-150 shrink-0"
            >
              <Eraser className="h-3.5 w-3.5" />
              清空缓冲
            </button>
          </>
        }
      />

      <div
        ref={scrollContainerRef}
        onScroll={handleScroll}
        role="log"
        aria-live={paused ? 'off' : 'polite'}
        aria-relevant="additions"
        aria-label="实时运行日志"
        className="h-[calc(100vh-165px)] min-h-[440px] overflow-y-auto rounded-xl border border-slate-800 bg-[#0B1120] p-4 font-mono text-xs"
      >
        {filteredLogs.length === 0 ? (
          <div className="py-16 text-center text-slate-400">暂无日志</div>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {virtualItems.map((virtualRow) => {
              const l = filteredLogs[virtualRow.index];
              if (!l) return null;
              return (
                <div
                  key={virtualRow.key}
                  data-index={virtualRow.index}
                  ref={rowVirtualizer.measureElement}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    transform: `translateY(${virtualRow.start}px)`,
                  }}
                  className="flex items-start gap-2.5 px-1.5 py-0.5 rounded leading-relaxed text-slate-200 hover:bg-slate-800/40"
                >
                  <span className="shrink-0 text-slate-400 tabular-nums select-none">
                    {l.formattedTime}
                  </span>
                  <span
                    className={`shrink-0 rounded px-1.5 font-medium text-[11.5px] ${logLevelBadgeClass(
                      l.level
                    )}`}
                  >
                    [{l.level}]
                  </span>
                  <span className="shrink-0 text-indigo-300">[{l.scope}]</span>
                  <span className="break-all text-slate-200">{l.message}</span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

export function LogsCenterPanel({
  mode,
  notify,
}: {
  mode: 'logs' | 'records';
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  if (mode === 'logs') {
    return <LiveLogsView notify={notify} />;
  }
  return <ExecutionRecordsView notify={notify} />;
}

function ExecutionRecordsView({
  notify,
}: {
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [recordTab, setRecordTab] = useState<'batches' | 'media'>('batches');
  const recordsTabPrefix = useId();
  const batchesPanelId = `${recordsTabPrefix}-panel-batches`;
  const mediaPanelId = `${recordsTabPrefix}-panel-media`;
  const [history, setHistory] = useState<[string, SyncExecutionStats][]>([]);
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(null);
  const [onlyEffective, setOnlyEffective] = useState(true);
  const [taskFilter, setTaskFilter] = useState('ALL');
  const [modeFilter, setModeFilter] = useState('ALL');
  const [mediaSearch, setMediaSearch] = useState('');
  const [mediaKindFilter, setMediaKindFilter] = useState<'ALL' | 'added' | 'deleted'>('ALL');
  const [detail, setDetail] = useState<{ ts: string; st: SyncExecutionStats } | null>(null);
  const [loading, setLoading] = useState(false);

  const loadRecords = useCallback(async () => {
    setLoading(true);
    try {
      const [hist, media] = await Promise.all([
        api.listHistory(),
        api.getDashboardMedia().catch(() => null),
      ]);
      setHistory(hist);
      if (media) setMediaData(media);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [notify]);

  useEffect(() => {
    loadRecords();
  }, [loadRecords]);

  const taskNames = useMemo(
    () => Array.from(new Set(history.map(([, s]) => s.task_name).filter(Boolean))),
    [history],
  );

  const effectiveHistory = useMemo(
    () => history.filter(([, st]) => hasEffectiveChanges(st)),
    [history],
  );

  const filteredHistory = useMemo(() => {
    return history.filter(([, st]) => {
      if (onlyEffective && !hasEffectiveChanges(st)) return false;
      if (taskFilter !== 'ALL' && st.task_name !== taskFilter) return false;
      if (modeFilter !== 'ALL' && st.mode !== modeFilter) return false;
      return true;
    });
  }, [history, onlyEffective, taskFilter, modeFilter]);

  const summaryStats = useMemo(() => {
    let created = 0;
    let updated = 0;
    let deleted = 0;
    let gc = 0;
    for (const [, st] of effectiveHistory) {
      created += st.strm_created;
      updated += st.strm_updated;
      deleted += st.strm_deleted;
      gc += st.meta_deleted_or_gc;
    }
    return {
      effectiveCount: effectiveHistory.length,
      hiddenEmptyCount: history.length - effectiveHistory.length,
      created,
      updated,
      deleted,
      gc,
    };
  }, [history, effectiveHistory]);

  const allMediaActivities = useMemo(() => {
    const merged: MediaActivityRecord[] = [
      ...(mediaData?.recent_added ?? []),
      ...(mediaData?.recent_deleted ?? []),
    ];
    merged.sort((a, b) => b.id - a.id);
    return merged.filter((r) => {
      const isAdd = r.action === 'added' || r.action === 'updated';
      if (mediaKindFilter === 'added' && !isAdd) return false;
      if (mediaKindFilter === 'deleted' && isAdd) return false;
      if (mediaSearch.trim()) {
        const q = mediaSearch.toLowerCase();
        const hay = `${r.media_title} ${r.file_name} ${r.task_name} ${r.episode_label}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [mediaData, mediaKindFilter, mediaSearch]);

  return (
    <div className="space-y-5">
        {/* 顶部 4 项精炼执行汇总 */}
        <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
          <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-5 py-4 shadow-sm">
            <div className="text-xs font-medium text-ink-muted">有效执行批次</div>
            <div className="mt-2 flex items-baseline gap-2">
              <span className="text-2xl font-bold font-mono text-slate-900 dark:text-zinc-50">
                {summaryStats.effectiveCount}
              </span>
              {summaryStats.hiddenEmptyCount > 0 && (
                <span className="text-xs text-ink-muted">
                  已折叠 {summaryStats.hiddenEmptyCount} 条空跑
                </span>
              )}
            </div>
          </div>

          <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-5 py-4 shadow-sm">
            <div className="text-xs font-medium text-ink-muted">累计新增 STRM</div>
            <div className="mt-2 text-2xl font-bold font-mono text-emerald-600 dark:text-emerald-400">
              +{summaryStats.created.toLocaleString()}
            </div>
          </div>

          <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-5 py-4 shadow-sm">
            <div className="text-xs font-medium text-ink-muted">累计更新 / 重写</div>
            <div className="mt-2 text-2xl font-bold font-mono text-blue-600 dark:text-blue-400">
              ~{summaryStats.updated.toLocaleString()}
            </div>
          </div>

          <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-5 py-4 shadow-sm">
            <div className="text-xs font-medium text-ink-muted">累计删除与回收</div>
            <div className="mt-2 flex items-baseline gap-2 font-mono">
              <span className="text-2xl font-bold text-rose-600 dark:text-rose-400">
                -{summaryStats.deleted.toLocaleString()}
              </span>
              {summaryStats.gc > 0 && (
                <span className="text-xs text-violet-600 dark:text-violet-400">
                  GC {summaryStats.gc} 元数据
                </span>
              )}
            </div>
          </div>
        </div>

        {/* 标签页切换：执行批次 vs 媒体变更明细 */}
        <UnderlineTabs
          ariaLabel="执行记录视图"
          idPrefix={recordsTabPrefix}
          active={recordTab}
          onChange={setRecordTab}
          tabs={[
            {
              key: 'batches',
              label: '执行批次记录',
              count: filteredHistory.length,
              panelId: batchesPanelId,
            },
            {
              key: 'media',
              label: '媒体增删明细',
              count: allMediaActivities.length,
              panelId: mediaPanelId,
            },
          ]}
          right={
            <button type="button" onClick={loadRecords} className={btnSecondaryCls}>
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} /> 刷新
            </button>
          }
        />

        {recordTab === 'batches' ? (
          <TabPanel
            id={batchesPanelId}
            labelledBy={`${recordsTabPrefix}-tab-batches`}
            className="space-y-4 focus:outline-none"
          >
            <Toolbar
              left={
                <div className="flex flex-wrap items-center gap-2.5">
                  <Filter className="h-3.5 w-3.5 text-ink-muted" />
                  <FilterSelect
                    label="按任务筛选"
                    value={taskFilter}
                    onChange={(e) => setTaskFilter(e.target.value)}
                    className={`${selectInlineCls} max-w-[240px]`}
                  >
                    <option value="ALL">全部任务</option>
                    {taskNames.map((n) => (
                      <option key={n} value={n}>
                        {n}
                      </option>
                    ))}
                  </FilterSelect>
                  <FilterSelect
                    label="按触发模式筛选"
                    value={modeFilter}
                    onChange={(e) => setModeFilter(e.target.value)}
                    className={`${selectInlineCls} w-36`}
                  >
                    <option value="ALL">全部触发模式</option>
                    <option value="RealtimeWebhook">GD 实时推送</option>
                    <option value="full_tree">目录树全量</option>
                    <option value="full_local">本地全量</option>
                    <option value="ScheduledIncremental">定时增量</option>
                  </FilterSelect>
                  <label className="inline-flex items-center gap-2 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-3 h-9 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer select-none">
                    <input
                      type="checkbox"
                      checked={onlyEffective}
                      onChange={(e) => setOnlyEffective(e.target.checked)}
                      className="rounded border-slate-300 text-blue-600 focus:ring-blue-500"
                    />
                    <span>隐藏无变更空跑（+0 / -0）</span>
                  </label>
                </div>
              }
            />

            <Panel noPad>
              <div className="overflow-x-auto">
                <table className="w-full border-collapse">
                  <thead>
                    <tr>
                      <th className={tableThCls}>执行时间</th>
                      <th className={tableThCls}>任务与触发方式</th>
                      <th className={tableThCls}>变更统计</th>
                      <th className={tableThCls}>变更内容预览</th>
                      <th className={tableThCls}>耗时</th>
                      <th className={stickyActionThCls}>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredHistory.length === 0 ? (
                      <tr>
                        <td colSpan={6} className="py-12 text-center text-sm text-ink-muted">
                          {onlyEffective && history.length > 0
                            ? '当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）'
                            : '暂无执行记录'}
                        </td>
                      </tr>
                    ) : (
                      filteredHistory.map(([ts, st], i) => {
                        const t = formatCompactTime(ts);
                        const hasAny = hasEffectiveChanges(st);
                        const previewLine = st.sample_actions?.[0]
                          ? cleanActionPreview(st.sample_actions[0])
                          : '';
                        const extraCount = Math.max(
                          0,
                          st.strm_created + st.strm_updated + st.strm_deleted - 1,
                        );
                        return (
                          <tr
                            key={i}
                            onClick={() => setDetail({ ts, st })}
                            className="group/row cursor-pointer hover:bg-slate-50/90 dark:hover:bg-zinc-800/50 transition-colors"
                          >
                            <td className={`${tableTdCls} whitespace-nowrap`}>
                              <div className="font-mono text-xs text-slate-700 dark:text-zinc-200">
                                {t.main}
                              </div>
                              <div className="text-[11px] text-ink-muted mt-0.5">
                                {t.rel}
                              </div>
                            </td>

                            <td className={`${tableTdCls} whitespace-nowrap`}>
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setDetail({ ts, st });
                                }}
                                className="font-semibold text-left text-slate-900 dark:text-zinc-100 hover:text-blue-600 dark:hover:text-blue-400 rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors"
                              >
                                {st.task_name}
                              </button>
                              <div className="mt-1">{modeBadge(st.mode, st.dry_run)}</div>
                            </td>

                            <td className={tableTdCls}>
                              <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs">
                                {st.strm_created > 0 && (
                                  <span className="rounded-md bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 font-semibold text-emerald-700 dark:text-emerald-400">
                                    +{st.strm_created.toLocaleString()} 新增
                                  </span>
                                )}
                                {st.strm_updated > 0 && (
                                  <span className="rounded-md bg-blue-50 dark:bg-blue-950/60 px-2 py-0.5 font-semibold text-blue-700 dark:text-blue-400">
                                    ~{st.strm_updated.toLocaleString()} 改写
                                  </span>
                                )}
                                {st.strm_deleted > 0 && (
                                  <span className="rounded-md bg-rose-50 dark:bg-rose-950/60 px-2 py-0.5 font-semibold text-rose-700 dark:text-rose-400">
                                    -{st.strm_deleted.toLocaleString()} 删除
                                  </span>
                                )}
                                {st.folders_fast_deleted > 0 && (
                                  <span className="rounded-md bg-rose-100 dark:bg-rose-950 px-2 py-0.5 text-rose-700 dark:text-rose-300">
                                    整目录×{st.folders_fast_deleted}
                                  </span>
                                )}
                                {st.meta_downloaded > 0 && (
                                  <span className="rounded-md bg-sky-50 dark:bg-sky-950/60 px-2 py-0.5 text-sky-700 dark:text-sky-400">
                                    元数据 +{st.meta_downloaded}
                                  </span>
                                )}
                                {st.meta_deleted_or_gc > 0 && (
                                  <span className="rounded-md bg-violet-50 dark:bg-violet-950/60 px-2 py-0.5 text-violet-700 dark:text-violet-400">
                                    GC {st.meta_deleted_or_gc}
                                  </span>
                                )}
                                {st.duplicate_siblings_spared > 0 && (
                                  <span className="rounded-md bg-amber-50 dark:bg-amber-950/60 px-2 py-0.5 text-amber-700 dark:text-amber-300">
                                    同名保护×{st.duplicate_siblings_spared}
                                  </span>
                                )}
                                {(st.errors?.length ?? 0) > 0 && (
                                  <span className="rounded-md bg-red-100 dark:bg-red-950 px-2 py-0.5 text-red-700 dark:text-red-300">
                                    异常 {st.errors.length}
                                  </span>
                                )}
                                {!hasAny && (
                                  <span className="text-ink-muted">无变更</span>
                                )}
                              </div>
                            </td>

                            <td className={`${tableTdCls} max-w-[340px]`}>
                              {previewLine ? (
                                <div className="flex items-center gap-1.5 min-w-0">
                                  <span
                                    className="font-mono text-xs text-slate-600 dark:text-zinc-300 truncate"
                                    title={previewLine}
                                  >
                                    {previewLine}
                                  </span>
                                  {extraCount > 0 && (
                                    <span className="shrink-0 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-[11px] text-ink-muted">
                                      等 {extraCount + 1} 项
                                    </span>
                                  )}
                                </div>
                              ) : (
                                <span className="text-xs text-ink-muted">-</span>
                              )}
                            </td>

                            <td className={`${tableTdCls} font-mono text-xs text-ink-muted whitespace-nowrap`}>
                              <span className="inline-flex items-center gap-1">
                                <Clock className="h-3 w-3 opacity-60" />
                                {formatDuration(st.duration_ms)}
                              </span>
                            </td>

                            <td className={stickyActionTdCls}>
                              <button
                                type="button"
                                aria-label={`查看 ${st.task_name} (${t.main}) 执行明细`}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setDetail({ ts, st });
                                }}
                                className={btnGhostCls}
                              >
                                明细
                              </button>
                            </td>
                          </tr>
                        );
                      })
                    )}
                  </tbody>
                </table>
              </div>
            </Panel>
          </TabPanel>
        ) : (
          /* Tab 2: 媒体增删明细 */
          <TabPanel
            id={mediaPanelId}
            labelledBy={`${recordsTabPrefix}-tab-media`}
            className="space-y-4 focus:outline-none"
          >
            <Toolbar
              left={
                <div className="flex flex-wrap items-center gap-2.5">
                  <div className="inline-flex rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5">
                    {(
                      [
                        ['ALL', '全部动态'],
                        ['added', '仅新增/洗版'],
                        ['deleted', '仅删除/回收'],
                      ] as const
                    ).map(([k, lbl]) => (
                      <button
                        key={k}
                        type="button"
                        onClick={() => setMediaKindFilter(k)}
                        className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
                          mediaKindFilter === k
                            ? 'bg-blue-600 text-white'
                            : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                        }`}
                      >
                        {lbl}
                      </button>
                    ))}
                  </div>
                  <SearchField
                    value={mediaSearch}
                    onChange={setMediaSearch}
                    label="按剧名、文件名或任务搜索"
                    placeholder="按剧名、文件名或任务搜索..."
                    className="w-64"
                  />
                </div>
              }
            />

            <Panel noPad>
              <div className="divide-y divide-slate-100 dark:divide-zinc-800">
                {allMediaActivities.length === 0 ? (
                  <div className="py-12 text-center text-sm text-ink-muted">
                    暂无匹配的媒体增删记录
                  </div>
                ) : (
                  allMediaActivities.map((rec) => {
                    const isAdd = rec.action === 'added' || rec.action === 'updated';
                    const isSpared = rec.action === 'spared';
                    const isFolderDel = rec.action === 'folder_deleted';
                    const posterSrc = rec.poster_url || undefined;
                    const t = formatCompactTime(rec.created_at);
                    return (
                      <div
                        key={rec.id}
                        className="flex items-center gap-4 px-5 py-3.5 hover:bg-slate-50/90 dark:hover:bg-zinc-800/50 transition-colors"
                      >
                        {posterSrc ? (
                          <img
                            src={posterSrc}
                            alt={rec.media_title}
                            loading="lazy"
                            className="h-14 w-10 rounded-md object-cover border border-slate-200 dark:border-zinc-700 shrink-0"
                          />
                        ) : (
                          <div
                            className={`h-14 w-10 rounded-md border flex items-center justify-center shrink-0 ${
                              isAdd
                                ? 'bg-emerald-50 dark:bg-emerald-950/50 text-emerald-600 border-emerald-200/70 dark:border-emerald-900'
                                : isSpared
                                ? 'bg-amber-50 dark:bg-amber-950/50 text-amber-600 border-amber-200/70 dark:border-amber-900'
                                : 'bg-rose-50 dark:bg-rose-950/50 text-rose-600 border-rose-200/70 dark:border-rose-900'
                            }`}
                          >
                            {isAdd ? (
                              <Film className="h-4 w-4" />
                            ) : isSpared ? (
                              <ShieldCheck className="h-4 w-4" />
                            ) : (
                              <Trash2 className="h-4 w-4" />
                            )}
                          </div>
                        )}

                        <div className="min-w-0 flex-1 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            {rec.emby_web_url ? (
                              <a
                                href={rec.emby_web_url}
                                target="_blank"
                                rel="noreferrer"
                                className="font-semibold text-sm text-slate-900 dark:text-zinc-100 hover:text-blue-600 inline-flex items-center gap-1"
                              >
                                <span>{rec.media_title || rec.file_name}</span>
                                <ExternalLink className="h-3 w-3 opacity-60" />
                              </a>
                            ) : (
                              <span className="font-semibold text-sm text-slate-900 dark:text-zinc-100">
                                {rec.media_title || rec.file_name}
                              </span>
                            )}
                            {rec.episode_label && (
                              <span className="rounded bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 font-mono text-xs text-slate-600 dark:text-zinc-300">
                                {rec.episode_label}
                              </span>
                            )}
                            {isAdd ? (
                              <span className="inline-flex items-center gap-1 rounded bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-400">
                                <FolderPlus className="h-3 w-3" />
                                {rec.action === 'updated' ? '洗版更新' : '新增入库'}
                              </span>
                            ) : (
                              <span
                                className={`inline-flex items-center gap-1 rounded px-2 py-0.5 text-xs font-medium ${
                                  isSpared
                                    ? 'bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300'
                                    : 'bg-rose-50 dark:bg-rose-950/60 text-rose-700 dark:text-rose-400'
                                }`}
                              >
                                <FolderMinus className="h-3 w-3" />
                                {isSpared ? '同名保护' : isFolderDel ? '整剧 O(1) 移除' : '单集移除'}
                              </span>
                            )}
                            {rec.meta_gc_count > 0 && (
                              <span className="rounded bg-violet-50 dark:bg-violet-950/60 px-2 py-0.5 font-mono text-xs text-violet-700 dark:text-violet-400">
                                同步回收 {rec.meta_gc_count} 个孤儿元数据
                              </span>
                            )}
                          </div>
                          <div className="font-mono text-xs text-ink-muted truncate">
                            {rec.rel_path || rec.file_name}
                          </div>
                        </div>

                        <div className="text-right shrink-0 space-y-0.5">
                          <div className="text-xs font-medium text-slate-600 dark:text-zinc-300">
                            {rec.task_name}
                          </div>
                          <div className="font-mono text-[11.5px] text-ink-muted">
                            {t.main} · {t.rel}
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </Panel>
          </TabPanel>
        )}

        {detail && (
          <Modal
            title={`执行明细 · ${detail.st.task_name}`}
            widthCls="max-w-3xl"
            onClose={() => setDetail(null)}
          >
            <div className="space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-muted">
                <div className="flex items-center gap-2">
                  {modeBadge(detail.st.mode, detail.st.dry_run)}
                  <span className="font-mono">{new Date(detail.ts).toLocaleString()}</span>
                </div>
                <span className="font-mono">耗时 {formatDuration(detail.st.duration_ms)}</span>
              </div>

              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-center font-mono">
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
                  <div className="text-[11px] text-ink-muted">新增 STRM</div>
                  <div className="mt-1 text-base font-bold text-emerald-600">
                    +{detail.st.strm_created}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
                  <div className="text-[11px] text-ink-muted">改写 STRM</div>
                  <div className="mt-1 text-base font-bold text-blue-600">
                    ~{detail.st.strm_updated}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
                  <div className="text-[11px] text-ink-muted">删除 STRM</div>
                  <div className="mt-1 text-base font-bold text-rose-600">
                    -{detail.st.strm_deleted}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5">
                  <div className="text-[11px] text-ink-muted">元数据 下/传/GC</div>
                  <div className="mt-1 text-base font-bold text-slate-700 dark:text-zinc-200">
                    {detail.st.meta_downloaded} / {detail.st.meta_uploaded} /{' '}
                    {detail.st.meta_deleted_or_gc}
                  </div>
                </div>
              </div>

              {detail.st.errors?.length > 0 && (
                <div className="rounded-lg border border-red-200 dark:border-red-900 bg-red-50 dark:bg-red-950/40 p-3 text-xs text-red-700 dark:text-red-300 space-y-1">
                  {detail.st.errors.map((err, i) => (
                    <div key={i}>{err}</div>
                  ))}
                </div>
              )}

              <div className="max-h-80 overflow-y-auto rounded-lg bg-slate-950 p-3.5 font-mono text-xs space-y-1.5">
                {detail.st.sample_actions?.length ? (
                  detail.st.sample_actions.map((line, idx) => (
                    <div
                      key={idx}
                      className={
                        line.startsWith('[+STRM]')
                          ? 'text-emerald-400'
                          : line.startsWith('[-')
                          ? 'text-rose-400'
                          : line.startsWith('[同名保护]')
                          ? 'text-amber-300'
                          : 'text-slate-200'
                      }
                    >
                      {line}
                    </div>
                  ))
                ) : (
                  <div className="py-6 text-center text-zinc-400">该批次无文件变更样本</div>
                )}
              </div>
            </div>
          </Modal>
        )}
      </div>
  );
}
