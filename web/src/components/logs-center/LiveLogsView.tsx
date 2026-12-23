import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import { logsApi } from '../../api/logs';
import { copyToClipboard } from '../../utils/clipboard';
import { getErrorMessage } from '../../utils/error';
import {
  clearSseLogs,
  getSseLogArrivalCount,
  reconnectSse,
  useSseLogArrivalCount,
  useSseLogs,
  useSseStatus,
  type DisplayLogEvent,
} from '../../stores/sseLogStore';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { LiveLogsDisconnectedBanner } from './LiveLogsDisconnectedBanner';
import { LiveLogsStream } from './LiveLogsStream';
import { LiveLogsToolbar } from './LiveLogsToolbar';
import { buildLogExportFilename, filterLiveLogs, formatPlainLogLine } from './logsCenterHelpers';
import { useLiveLogsVirtualScroll } from './useLiveLogsVirtualScroll';
import { useRuntimeLogLevel } from './useRuntimeLogLevel';

export function LiveLogsView() {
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
  const { logLevelStatus, logLevelBusy, changeRuntimeLogLevel } = useRuntimeLogLevel();

  useEffect(() => {
    if (!paused) setFrozen(logs);
  }, [logs, paused]);

  const pausedDelta = paused ? Math.max(0, arrivalCount - pausedAtCount) : 0;

  const filteredLogs = useMemo(
    () => filterLiveLogs(frozen, level, kw, newestFirst),
    [frozen, level, kw, newestFirst]
  );

  const handleUnlockAutoScroll = useCallback(() => {
    setAutoScrollLock(false);
  }, []);

  const { scrollContainerRef, rowVirtualizer, scrollToBottom, handleScroll } =
    useLiveLogsVirtualScroll({
      filteredLogs,
      newestFirst,
      autoScrollLock,
      paused,
      onUnlockAutoScroll: handleUnlockAutoScroll,
    });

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

  return (
    <div className="flex flex-1 min-h-0 flex-col gap-3">
      <LiveLogsToolbar
        state={{
          count: filteredLogs.length,
          level,
          keyword: kw,
          newestFirst,
          autoScrollLock,
          paused,
          pausedDelta,
          sseStatus,
          logLevelStatus,
          logLevelBusy,
        }}
        actions={{
          onChangeRuntimeLogLevel: (lvl) => void changeRuntimeLogLevel(lvl),
          onReconnect: reconnectSse,
          onLevelChange: setLevel,
          onKeywordChange: setKw,
          onToggleSortOrder: handleToggleSortOrder,
          onToggleAutoScrollLock: handleToggleAutoScrollLock,
          onTogglePause: handleTogglePause,
          onCopyVisible: () => void handleCopyVisible(),
          onExportLogs: handleExportLogs,
          onClearBuffer: () => void handleClearBuffer(),
        }}
      />

      {sseStatus === 'disconnected' && <LiveLogsDisconnectedBanner onReconnect={reconnectSse} />}

      <LiveLogsStream
        headingId={logStreamHeadingId}
        filteredLogs={filteredLogs}
        paused={paused}
        scrollContainerRef={scrollContainerRef}
        rowVirtualizer={rowVirtualizer}
        onScroll={handleScroll}
      />
    </div>
  );
}
