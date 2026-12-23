import { resetActiveJobsStore } from '../../stores/activeJobsStore';
import { abortAppDomainRequests, resetAppDomainsStore } from '../../stores/appDomainsStore';
import { resetOverviewStore } from '../../stores/overviewStore';
import { runSessionResetHandlers } from '../../stores/sessionResetRegistry';
import { clearSseLogs, syncSseConnection } from '../../stores/sseLogStore';
import { clearAllToasts } from '../../stores/toastStore';

export function cleanupAppSessionOnUnmount(): void {
  abortAppDomainRequests();
  clearAllToasts();
}

export function resetAppSessionStores(): void {
  syncSseConnection(false);
  clearSseLogs();
  clearAllToasts();
  resetAppDomainsStore();
  resetOverviewStore();
  resetActiveJobsStore();
  runSessionResetHandlers();
}
