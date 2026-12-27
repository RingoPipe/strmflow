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
    scope,
    availableScopes,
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
    setScope,
    setKeyword,
    handleToggleSortOrder,
    handleToggleAutoScrollLock,
    handleTogglePause,
    isMounted,
    resetBufferState,
  } = useLiveLogsState();

  const handleChangeRuntimeLogLevel = useCallback(
    (nextLevel: string) => {
      const normalized = nextLevel.toLowerCase();
      if (normalized === 'debug' || normalized === 'trace') {
        setLevel((prev) =>
          prev !== 'ALL' && prev !== 'DEBUG' && prev !== 'TRACE' ? 'ALL' : prev
        );
      }
      void changeRuntimeLogLevel(nextLevel);
    },
    [changeRuntimeLogLevel, setLevel]
  );

  const handleSelectScope = useCallback(
    (targetScope: string) => {
      setScope((prev) => (prev === targetScope ? 'ALL' : targetScope));
    },
    [setScope]
  );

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
          scope,
          availableScopes,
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
          onChangeRuntimeLogLevel: handleChangeRuntimeLogLevel,
          onReconnect: reconnectSse,
          onLevelChange: setLevel,
          onScopeChange: setScope,
          onKeywordChange: setKeyword,
          onToggleSortOrder: handleToggleSortOrder,
          onToggleAutoScrollLock: handleToggleAutoScrollLock,
          onTogglePause: handleTogglePause,
          onCopyVisible: () => void copyVisibleLogs(filteredLogs),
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
        activeScope={scope}
        onSelectScope={handleSelectScope}
      />
    </div>
  );
}
