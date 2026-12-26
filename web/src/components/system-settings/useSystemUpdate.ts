import { useCallback, useEffect, useState } from 'react';
import { authApi } from '../../api/auth';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { notify } from '../../stores/toastStore';
import type { UpdateConfig, UpdateStatusSnapshot } from '../../types/config';
import { getErrorMessage } from '../../utils/error';
import { sanitizeErrorMessage } from './systemSettingsHelpers';
import { useRestartPolling } from './system-update/useRestartPolling';
import { useSystemUpdateActions } from './system-update/useSystemUpdateActions';

export function useSystemUpdate(channel: UpdateConfig['channel']) {
  const [status, setStatus] = useState<UpdateStatusSnapshot | null>(null);
  const { loading, run: runLoadStatus } = useAbortableRequest({ initialLoading: true });
  const { restarting, startRestartPolling } = useRestartPolling();

  const loadStatus = useCallback(
    async (channelOverride?: string) => {
      await runLoadStatus(
        (signal) => authApi.getUpdateStatus({ channel: channelOverride, signal }),
        {
          onSuccess: (snap) => setStatus(snap),
          onError: (err) => notify('error', sanitizeErrorMessage(getErrorMessage(err))),
        }
      );
    },
    [runLoadStatus]
  );

  const {
    checking,
    applying,
    confirmDrift,
    setConfirmDrift,
    handleCheck,
    handleApply,
    handleCopyCommand,
  } = useSystemUpdateActions({
    channel,
    status,
    setStatus,
    loadStatus,
    startRestartPolling,
  });

  useEffect(() => {
    setConfirmDrift(false);
    void loadStatus(channel);
  }, [loadStatus, channel, setConfirmDrift]);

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
