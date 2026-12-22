import type { AppDomainKey } from './types';

let jobPollTriggerHandler: (() => void) | null = null;

export function domainsForCompletedJobs(jobKinds: Iterable<string>): AppDomainKey[] {
  const domains = new Set<AppDomainKey>(['overview']);
  for (const kind of jobKinds) {
    if (kind === 'task_sync') {
      domains.add('tasks');
      domains.add('approvals');
    } else if (kind === 'tree_pull' || kind === 'drive_inc' || kind === 'drive_dedupe') {
      domains.add('drives');
      if (kind === 'drive_inc') {
        domains.add('tasks');
        domains.add('approvals');
      }
    } else if (kind.startsWith('sa_') || kind.startsWith('pool_') || kind.startsWith('account_')) {
      domains.add('accounts');
    } else {
      domains.add('drives');
      domains.add('tasks');
      domains.add('approvals');
    }
  }
  return Array.from(domains);
}

export function registerJobPollTrigger(handler: (() => void) | null): () => void {
  jobPollTriggerHandler = handler;
  return () => {
    if (jobPollTriggerHandler === handler) {
      jobPollTriggerHandler = null;
    }
  };
}

export function triggerJobPoll(): void {
  jobPollTriggerHandler?.();
}
