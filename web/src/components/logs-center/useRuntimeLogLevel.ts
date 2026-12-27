import { useCallback, useEffect, useRef, useState } from 'react';
import { type LogLevelStatus, logsApi } from '../../api/logs';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';

export function useRuntimeLogLevel() {
  const [logLevelStatus, setLogLevelStatus] = useState<LogLevelStatus | null>(null);
  const [logLevelBusy, setLogLevelBusy] = useState(false);
  const logLevelFetchAbortRef = useRef<AbortController | null>(null);
  const logLevelBusyRef = useRef(false);
  const mountedRef = useRef(true);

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
    };
  }, []);

  const changeRuntimeLogLevel = useCallback(async (nextLevel: string) => {
    if (!mountedRef.current || logLevelBusyRef.current) return;
    logLevelBusyRef.current = true;
    setLogLevelBusy(true);
    logLevelFetchAbortRef.current?.abort();
    logLevelFetchAbortRef.current = null;
    try {
      const res = await logsApi.setLogLevel(nextLevel);
      if (!mountedRef.current) return;
      setLogLevelStatus(res);
      if (res.overridden) {
        notify('info', `当前日志级别由启动参数锁定 (${res.effective_level})，已保存配置但暂未生效`);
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
  }, []);

  return {
    logLevelStatus,
    logLevelBusy,
    changeRuntimeLogLevel,
  };
}
