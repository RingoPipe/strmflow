import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { authApi } from '../../../api/auth';
import { notify } from '../../../stores/toastStore';
import type { UpdateConfig, UpdateStatusSnapshot } from '../../../types/config';
import { copyToClipboard } from '../../../utils/clipboard';
import { getErrorMessage } from '../../../utils/error';

interface UseSystemUpdateActionsOptions {
  channel: UpdateConfig['channel'];
  status: UpdateStatusSnapshot | null;
  setStatus: Dispatch<SetStateAction<UpdateStatusSnapshot | null>>;
  loadStatus: (channelOverride?: string) => Promise<void>;
  startRestartPolling: (initialBootId: string | null) => void;
}

export function useSystemUpdateActions({
  channel,
  status,
  setStatus,
  loadStatus,
  startRestartPolling,
}: UseSystemUpdateActionsOptions) {
  const [checking, setChecking] = useState(false);
  const [applying, setApplying] = useState(false);
  const [confirmDrift, setConfirmDrift] = useState(false);
  const mountedRef = useRef(true);
  const activeChannelRef = useRef(channel);
  activeChannelRef.current = channel;
  const checkingRef = useRef(false);
  const applyingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleCheck = async () => {
    if (checkingRef.current || applyingRef.current) return;
    const requestedChannel = channel;
    checkingRef.current = true;
    setChecking(true);
    setConfirmDrift(false);
    try {
      const snap = await authApi.checkUpdate(requestedChannel);
      if (!mountedRef.current || activeChannelRef.current !== requestedChannel) return;
      setStatus(snap);
      if (snap.latest?.has_update) {
        notify('info', `发现新版本 ${snap.latest.latest_version}`);
      } else {
        notify('success', `当前已是最新版本（v${snap.current_version}）`);
      }
    } catch (err: unknown) {
      if (!mountedRef.current || activeChannelRef.current !== requestedChannel) return;
      notify('error', getErrorMessage(err));
    } finally {
      checkingRef.current = false;
      if (mountedRef.current) {
        setChecking(false);
      }
    }
  };

  const handleApply = async (allowDrift: boolean) => {
    if (applyingRef.current || checkingRef.current) return;
    if (status?.compose_drift_warning && !allowDrift) {
      setConfirmDrift(true);
      return;
    }
    const requestedChannel = channel;
    applyingRef.current = true;
    setApplying(true);
    setConfirmDrift(false);
    try {
      const res = await authApi.applyUpdate({
        channel: requestedChannel,
        allow_channel_switch: allowDrift,
      });
      notify(res.started ? 'success' : 'info', res.message);
      if (!mountedRef.current) return;
      if (res.will_restart) {
        startRestartPolling(status?.boot_id ?? null);
      } else {
        await loadStatus(activeChannelRef.current);
      }
    } catch (err: unknown) {
      if (!mountedRef.current) return;
      notify('error', getErrorMessage(err));
    } finally {
      applyingRef.current = false;
      if (mountedRef.current) {
        setApplying(false);
      }
    }
  };

  const handleCopyCommand = async () => {
    if (!status?.manual_command) return;
    const copied = await copyToClipboard(status.manual_command);
    if (!mountedRef.current) return;
    if (copied) {
      notify('success', '更新命令已复制到剪贴板');
    } else {
      notify('error', '复制失败，请手动选中复制');
    }
  };

  return {
    checking,
    applying,
    confirmDrift,
    setConfirmDrift,
    handleCheck,
    handleApply,
    handleCopyCommand,
  };
}
