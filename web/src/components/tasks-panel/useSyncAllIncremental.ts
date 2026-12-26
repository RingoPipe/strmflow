import { useCallback, useState } from 'react';
import { integrationsApi } from '../../api/integrations';
import { refreshTasksDomain, triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';

export function useSyncAllIncremental() {
  const [syncingAll, setSyncingAll] = useState(false);

  const handleSyncAllIncremental = useCallback(async () => {
    setSyncingAll(true);
    try {
      const res = await integrationsApi.actionSyncAllIncremental();
      notify('success', res.message);
      triggerJobPoll();
      void refreshTasksDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSyncingAll(false);
    }
  }, []);

  return { syncingAll, handleSyncAllIncremental };
}
