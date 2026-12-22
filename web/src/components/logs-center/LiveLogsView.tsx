import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { AlertTriangle } from 'lucide-react';
import { type LogLevelStatus, logsApi } from '../../api/logs';
import { getErrorMessage } from '../../utils/error';
import { copyToClipboard } from '../../utils/clipboard';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../../utils/virtualizer';
import {
  clearSseLogs,
  getSseLogArrivalCount,
  reconnectSse,
  useSseLogArrivalCount,
  useSseLogs,
  useSseStatus,
  type DisplayLogEvent,
} from '../../stores/sseLogStore';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { useConfirm } from '../ui/confirmContext';
import { LiveLogsToolbar } from './LiveLogsToolbar';
import {
  buildLogExportFilename,
  filterLiveLogs,
  formatPlainLogLine,
  logLevelBadgeClass,
} from './logsCenterHelpers';
import type { LogsNotifyFn } from './logsCenterTypes';

export function LiveLogsView({ notify }: { notify: LogsNotifyFn }) {
  const logStreamHeadingId = useId();
  const confirm = useConfirm();
  const logs = useSseLogs();
  const arrivalCount = useSseLogArrivalCount();
  const sseStatus = useSseStatus();
  const [level, setLevel] = useState('ALL');
  const [kw, setKw] = useState('');
  const [newestFirst, setNewestFirst] = useState(true);
  const [autoScrollLock, setAutoScrollLock] = useState(false);
  const [paused, setPaused] = useState(false);
  const [pausedAtCount, setPausedAtCount] = useState(arrivalCount);
  const [frozen, setFrozen] = useState<DisplayLogEvent[]>(logs);
  const [logLevelStatus, setLogLevelStatus] = useState<LogLevelStatus | null>(null);
  const [logLevelBusy, setLogLevelBusy] = useState(false);
  const logLevelFetchAbortRef = useRef<AbortController | null>(null);
  const logLevelBusyRef = useRef(false);
  const mountedRef = useRef(true);
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const programmaticScrollRef = useRef(false);
  const programmaticScrollRafRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    const controller = new AbortController();
    logLevelFetchAbortRef.current = controller;
    void logsApi
      .getLogLevel({ signal: controller.signal })
      .then((status) => {
        if (!controller.signal.aborted && mountedRef.current) setLogLevelStatus(status);
      })
      .catch(() => {});
    return () => {
      mountedRef.current = false;
      controller.abort();
      logLevelFetchAbortRef.current = null;
      if (programmaticScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(programmaticScrollRafRef.current);
      }
    };
  }, []);

  const handleChangeRuntimeLogLevel = useCallback(
    async (nextLevel: string) => {
      if (logLevelBusyRef.current) return;
      logLevelBusyRef.current = true;
      setLogLevelBusy(true);
      logLevelFetchAbortRef.current?.abort();
      logLevelFetchAbortRef.current = null;
      try {
        const res = await logsApi.setLogLevel(nextLevel);
        if (!mountedRef.current) return;
        setLogLevelStatus(res);
        if (res.overridden) {
          notify(
            'info',
            `当前日志级别由启动参数锁定 (${res.effective_level})，已保存配置但暂未生效`
          );
        } else {
          notify(
            'success',
            nextLevel === 'debug' ? '已开启 Debug 调试日志模式' : '已切换为标准 info 日志模式'
          );
        }
      } catch (e: unknown) {
        if (mountedRef.current) {
          notify('error', getErrorMessage(e, '切换日志级别失败'));
        }
      } finally {
        logLevelBusyRef.current = false;
        if (mountedRef.current) {
          setLogLevelBusy(false);
        }
      }
    },
    [notify]
  );

  useEffect(() => {
    if (!paused) setFrozen(logs);
  }, [logs, paused]);

  const pausedDelta = paused ? Math.max(0, arrivalCount - pausedAtCount) : 0;

  const filteredLogs = useMemo(
    () => filterLiveLogs(frozen, level, kw, newestFirst),
    [frozen, level, kw, newestFirst]
  );

  const rowVirtualizer = useVirtualizer({
    count: filteredLogs.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 44,
    overscan: 12,
    initialRect: DEFAULT_VIRTUAL_INITIAL_RECT,
    observeElementRect: observeVirtualElementRect,
    measureElement: measureVirtualElement,
    getItemKey: (index) => {
      const item = filteredLogs[index];
      return item ? `${item.id}:${item.timestamp}:${item.scope}` : index;
    },
  });

  const scrollToBottom = useCallback(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    programmaticScrollRef.current = true;
    if (programmaticScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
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
      const link = document.createElement('a');
      link.href = url;
      link.download = buildLogExportFilename();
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
      await logsApi.clearMemLogs();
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
    <div className="flex flex-1 min-h-0 flex-col gap-3">
      <LiveLogsToolbar
        count={filteredLogs.length}
        level={level}
        keyword={kw}
        newestFirst={newestFirst}
        autoScrollLock={autoScrollLock}
        paused={paused}
        pausedDelta={pausedDelta}
        sseStatus={sseStatus}
        logLevelStatus={logLevelStatus}
        logLevelBusy={logLevelBusy}
        onChangeRuntimeLogLevel={(lvl) => void handleChangeRuntimeLogLevel(lvl)}
        onReconnect={reconnectSse}
        onLevelChange={setLevel}
        onKeywordChange={setKw}
        onToggleSortOrder={handleToggleSortOrder}
        onToggleAutoScrollLock={handleToggleAutoScrollLock}
        onTogglePause={handleTogglePause}
        onCopyVisible={() => void handleCopyVisible()}
        onExportLogs={handleExportLogs}
        onClearBuffer={() => void handleClearBuffer()}
      />

      {sseStatus === 'disconnected' && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-border-warning bg-surface-warning px-3.5 py-2 text-xs text-ink-warning shrink-0"
        >
          <div className="flex items-center gap-2 font-medium">
            <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden="true" />
            <span>实时日志流已断开，新日志暂不会自动推送。</span>
          </div>
          <button
            type="button"
            onClick={reconnectSse}
            className="inline-flex items-center justify-center rounded-md border border-border-warning bg-surface-card hover:bg-surface-warning-hover px-2.5 py-1 max-lg:min-h-[44px] max-lg:min-w-[44px] text-xs font-semibold text-ink-warning transition-colors duration-150 shrink-0"
          >
            立即重连
          </button>
        </div>
      )}

      <section aria-labelledby={logStreamHeadingId} className="flex-1 min-h-0 flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <h2
              id={logStreamHeadingId}
              className="text-[13.5px] font-semibold leading-snug tracking-tight text-ink-primary"
            >
              实时日志流
            </h2>
            <span className="inline-flex items-center rounded-full bg-surface-subtle border border-border-subtle px-2 py-0.5 font-mono text-[11px] leading-none text-ink-secondary tabular-nums">
              {filteredLogs.length}
            </span>
          </div>
        </div>
        <ScrollableRegion
          ref={scrollContainerRef}
          onScroll={handleScroll}
          role="log"
          aria-live={paused ? 'off' : 'polite'}
          aria-relevant="additions"
          label="实时运行日志"
          className="flex-1 min-h-[240px] overflow-y-auto rounded-xl border border-border-default bg-surface-terminal p-2.5 sm:p-4 font-mono text-xs"
        >
          {filteredLogs.length === 0 ? (
            <div className="py-16 text-center text-ink-muted">暂无日志</div>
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
                    className="flex flex-col sm:flex-row sm:items-start gap-1 sm:gap-2.5 px-2 py-2 sm:py-0.5 rounded-md border-b border-border-subtle sm:border-b-0 leading-relaxed text-slate-700 dark:text-[#d6dce6] hover:bg-black/[0.03] dark:hover:bg-white/[0.035]"
                  >
                    <div className="flex items-center gap-1.5 sm:contents min-w-0">
                      <span className="shrink-0 text-[11px] sm:text-xs text-slate-600 dark:text-slate-400 tabular-nums select-none">
                        {l.formattedTime}
                      </span>
                      <span
                        className={`shrink-0 rounded px-1.5 py-0.5 sm:py-0 font-medium text-[10.5px] sm:text-[11.5px] leading-tight ${logLevelBadgeClass(
                          l.level
                        )}`}
                      >
                        [{l.level}]
                      </span>
                      <span className="truncate sm:shrink-0 text-[11px] sm:text-xs text-emerald-700 dark:text-emerald-300">
                        [{l.scope}]
                      </span>
                    </div>
                    <span className="break-words [overflow-wrap:anywhere] text-[12.5px] sm:text-xs leading-[1.6] text-slate-800 dark:text-[#d6dce6] sm:min-w-0 sm:flex-1">
                      {l.message}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </ScrollableRegion>
      </section>
    </div>
  );
}
