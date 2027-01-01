import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  getSseLogArrivalCount,
  useSseLogArrivalCount,
  useSseLogs,
  useSseStatus,
  type DisplayLogEvent,
} from '../../../stores/sseLogStore';
import { collectActiveLogScopes, filterLiveLogs } from '../logsCenterHelpers';
import { useLiveLogsVirtualScroll } from '../useLiveLogsVirtualScroll';

export function useLiveLogsState() {
  const logs = useSseLogs();
  const arrivalCount = useSseLogArrivalCount();
  const sseStatus = useSseStatus();
  const [level, setLevel] = useState('ALL');
  const [scope, setScope] = useState('ALL');
  const [keyword, setKeyword] = useState('');
  const [newestFirst, setNewestFirst] = useState(true);
  const [autoScrollLock, setAutoScrollLock] = useState(false);
  const [paused, setPaused] = useState(false);
  const [pausedAtCount, setPausedAtCount] = useState(arrivalCount);
  const [frozen, setFrozen] = useState<DisplayLogEvent[]>(logs);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!paused) setFrozen(logs);
  }, [logs, paused]);

  const pausedDelta = paused ? Math.max(0, arrivalCount - pausedAtCount) : 0;

  const availableScopes = useMemo(() => collectActiveLogScopes(frozen), [frozen]);

  const filteredLogs = useMemo(
    () => filterLiveLogs(frozen, level, keyword, newestFirst, scope),
    [frozen, level, keyword, newestFirst, scope]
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

  const handleToggleSortOrder = useCallback(() => {
    const next = !newestFirst;
    setNewestFirst(next);
    setAutoScrollLock(!next);
  }, [newestFirst]);

  const handleToggleAutoScrollLock = useCallback(() => {
    const next = !autoScrollLock;
    setAutoScrollLock(next);
    if (next) {
      scrollToBottom();
    }
  }, [autoScrollLock, scrollToBottom]);

  const handleTogglePause = useCallback(() => {
    if (!paused) {
      setPausedAtCount(getSseLogArrivalCount());
      setPaused(true);
      return;
    }
    setFrozen(logs);
    setPaused(false);
  }, [logs, paused]);

  const isMounted = useCallback(() => mountedRef.current, []);

  const resetBufferState = useCallback(() => {
    if (!mountedRef.current) return;
    setFrozen([]);
    setPausedAtCount(getSseLogArrivalCount());
  }, []);

  return {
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
  };
}
