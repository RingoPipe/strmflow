import { useCallback, useId, useRef } from 'react';
import { reconnectSse } from '../../stores/sseLogStore';
import { useConfirm } from '../ui/confirmContext';
import { LiveLogsDisconnectedBanner } from './LiveLogsDisconnectedBanner';
import { LiveLogsStream } from './LiveLogsStream';
import { LiveLogsToolbar } from './LiveLogsToolbar';
import {
  clearLiveLogsBuffer,
  copyVisibleLogs,
  exportVisibleLogs,
} from './live-logs/liveLogsActions';
import { useLiveLogsState } from './live-logs/useLiveLogsState';
import { useRuntimeLogLevel } from './useRuntimeLogLevel';

export function LiveLogsView() {
  const logStreamHeadingId = useId();
  const confirm = useConfirm();
  const clearBusyRef = useRef(false);
  const { logLevelStatus, logLevelBusy, changeRuntimeLogLevel } = useRuntimeLogLevel();
  const {
    sseStatus,
    level,
    keyword,
    newestFirst,
    autoScrollLock,
    paused,
    pausedDelta,
    filteredLogs,
    scrollContainerRef,
    rowVirtualizer,
    handleScroll,
    setLevel,
    setKeyword,
    handleToggleSortOrder,
    handleToggleAutoScrollLock,
    handleTogglePause,
    isMounted,
    resetBufferState,
  } = useLiveLogsState();

  const handleClearBuffer = useCallback(async () => {
    if (clearBusyRef.current) return;
    clearBusyRef.current = true;
    try {
      await clearLiveLogsBuffer(confirm, resetBufferState, { isMounted });
    } finally {
      clearBusyRef.current = false;
    }
  }, [confirm, isMounted, resetBufferState]);

  return (
    <div className="flex flex-1 min-h-0 flex-col gap-3">
      <LiveLogsToolbar
        state={{
          count: filteredLogs.length,
          level,
          keyword,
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
          onKeywordChange: setKeyword,
          onToggleSortOrder: handleToggleSortOrder,
          onToggleAutoScrollLock: handleToggleAutoScrollLock,
          onTogglePause: handleTogglePause,
          onCopyVisible: () => void copyVisibleLogs(filteredLogs, { isMounted }),
          onExportLogs: () => exportVisibleLogs(filteredLogs),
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
