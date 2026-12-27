import { resetActiveJobsStore } from '../../stores/activeJobsStore';
import { abortAppDomainRequests, resetAppDomainsStore } from '../../stores/appDomainsStore';
import { resetOverviewStore } from '../../stores/overviewStore';
import { runSessionResetHandlers } from '../../stores/sessionResetRegistry';
import { clearSseLogs, syncSseConnection } from '../../stores/sseLogStore';
import { clearAllToasts } from '../../stores/toastStore';

function runResetStep(step: () => void): void {
  try {
    step();
  } catch {
    // Isolate individual reset failures so remaining session cleanup still executes.
  }
}

export function cleanupAppSessionOnUnmount(): void {
  runResetStep(abortAppDomainRequests);
  runResetStep(clearAllToasts);
}

export function resetAppSessionStores(): void {
  runResetStep(() => syncSseConnection(false));
  runResetStep(clearSseLogs);
  runResetStep(clearAllToasts);
  runResetStep(resetAppDomainsStore);
  runResetStep(resetOverviewStore);
  runResetStep(resetActiveJobsStore);
  runResetStep(runSessionResetHandlers);
}
