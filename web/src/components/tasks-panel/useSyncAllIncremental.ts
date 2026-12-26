import { useCallback, useEffect, useRef, useState } from 'react';
import { integrationsApi } from '../../api/integrations';
import { refreshTasksDomain, triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';

export function useSyncAllIncremental() {
  const [syncingAll, setSyncingAll] = useState(false);
  const syncingAllRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleSyncAllIncremental = useCallback(async () => {
    if (syncingAllRef.current) return;
    syncingAllRef.current = true;
    setSyncingAll(true);
    try {
      const res = await integrationsApi.actionSyncAllIncremental();
      notify('success', res?.message || '已触发全盘增量同步');
      triggerJobPoll();
      void Promise.resolve(refreshTasksDomain()).catch(() => undefined);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      syncingAllRef.current = false;
      if (mountedRef.current) {
        setSyncingAll(false);
      }
    }
  }, []);

  return { syncingAll, handleSyncAllIncremental };
}
