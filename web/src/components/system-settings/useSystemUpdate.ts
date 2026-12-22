import { useCallback, useEffect, useRef, useState } from 'react';
import { authApi } from '../../api/auth';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { notify } from '../../stores/toastStore';
import type { UpdateConfig, UpdateStatusSnapshot } from '../../types/config';
import { copyToClipboard } from '../../utils/clipboard';
import { getErrorMessage } from '../../utils/error';
import {
  parseHealthzBootId,
  RESTART_POLL_INTERVAL_MS,
  RESTART_POLL_MAX_ATTEMPTS,
} from './systemUpdateHelpers';

export function useSystemUpdate(channel: UpdateConfig['channel']) {
  const [status, setStatus] = useState<UpdateStatusSnapshot | null>(null);
  const { loading, run: runLoadStatus } = useAbortableRequest({ initialLoading: true });
  const [checking, setChecking] = useState(false);
  const [applying, setApplying] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [confirmDrift, setConfirmDrift] = useState(false);

  const pollTimerRef = useRef<number | null>(null);
  const pollAbortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);

  const stopRestartPolling = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    if (pollAbortRef.current) {
      pollAbortRef.current.abort();
      pollAbortRef.current = null;
    }
  }, []);

  const loadStatus = useCallback(
    async (channelOverride?: string) => {
      await runLoadStatus(
        (signal) => authApi.getUpdateStatus({ channel: channelOverride, signal }),
        {
          onSuccess: (snap) => setStatus(snap),
          onError: (err) => notify('error', getErrorMessage(err)),
        }
      );
    },
    [runLoadStatus]
  );

  useEffect(() => {
    void loadStatus(channel);
  }, [loadStatus, channel]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopRestartPolling();
      setRestarting(false);
    };
  }, [stopRestartPolling]);

  const startRestartPolling = useCallback(
    (initialBootId: string | null) => {
      stopRestartPolling();
      setRestarting(true);
      let attempts = 0;
      let sawOffline = false;
      let baselineBootId = initialBootId?.trim() || null;

      const pollOnce = async () => {
        pollTimerRef.current = null;
        if (!mountedRef.current) return;
        attempts += 1;
        const ctrl = new AbortController();
        pollAbortRef.current = ctrl;
        try {
          const resp = await fetch('/healthz', { cache: 'no-store', signal: ctrl.signal });
          if (!mountedRef.current || ctrl.signal.aborted) return;
          if (!resp.ok) {
            sawOffline = true;
          } else {
            let bootId: string | null = null;
            try {
              bootId = parseHealthzBootId(await resp.json());
            } catch {
              // Fall back to /readyz check after an offline transition if /healthz is non-JSON.
            }
            if (!mountedRef.current || ctrl.signal.aborted) return;

            if (baselineBootId && bootId) {
              if (bootId !== baselineBootId) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            } else if (!baselineBootId && !sawOffline && bootId) {
              baselineBootId = bootId;
            } else if (sawOffline) {
              const readyResp = await fetch('/readyz', {
                cache: 'no-store',
                signal: ctrl.signal,
              });
              if (!mountedRef.current || ctrl.signal.aborted) return;
              if (readyResp.ok) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            }
          }
        } catch {
          if (!mountedRef.current || ctrl.signal.aborted) return;
          sawOffline = true;
        } finally {
          if (pollAbortRef.current === ctrl) {
            pollAbortRef.current = null;
          }
        }

        if (!mountedRef.current) return;
        if (attempts >= RESTART_POLL_MAX_ATTEMPTS) {
          stopRestartPolling();
          setRestarting(false);
          notify('info', '等待重启超时，请手动刷新页面确认新版本状态');
          return;
        }
        pollTimerRef.current = window.setTimeout(() => {
          void pollOnce();
        }, RESTART_POLL_INTERVAL_MS);
      };

      pollTimerRef.current = window.setTimeout(() => {
        void pollOnce();
      }, RESTART_POLL_INTERVAL_MS);
    },
    [stopRestartPolling]
  );

  const handleCheck = async () => {
    setChecking(true);
    setConfirmDrift(false);
    try {
      const snap = await authApi.checkUpdate(channel);
      setStatus(snap);
      if (snap.latest?.has_update) {
        notify('info', `发现新版本 ${snap.latest.latest_version}`);
      } else {
        notify('success', `当前已是最新版本（v${snap.current_version}）`);
      }
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      setChecking(false);
    }
  };

  const handleApply = async (allowDrift: boolean) => {
    if (status?.compose_drift_warning && !allowDrift) {
      setConfirmDrift(true);
      return;
    }
    setApplying(true);
    setConfirmDrift(false);
    try {
      const res = await authApi.applyUpdate({
        channel,
        allow_channel_switch: allowDrift,
      });
      notify(res.started ? 'success' : 'info', res.message);
      if (res.will_restart) {
        startRestartPolling(status?.boot_id ?? null);
      } else {
        await loadStatus(channel);
      }
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      setApplying(false);
    }
  };

  const handleCopyCommand = async () => {
    if (!status?.manual_command) return;
    const copied = await copyToClipboard(status.manual_command);
    if (copied) {
      notify('success', '更新命令已复制到剪贴板');
    } else {
      notify('error', '复制失败，请手动选中复制');
    }
  };

  return {
    status,
    loading,
    checking,
    applying,
    restarting,
    confirmDrift,
    setConfirmDrift,
    handleCheck,
    handleApply,
    handleCopyCommand,
  };
}
