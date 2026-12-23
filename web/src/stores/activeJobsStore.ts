import { useSyncExternalStore } from 'react';
import {
  getActiveJobsSnapshot,
  getActiveJobsStateSnapshot,
  getJobAnnouncementSnapshot,
  subscribeAnnouncement,
  subscribeJobs,
} from './active-jobs/state';
import type { ActiveJob } from '../types/common';
import type { ActiveJobsState } from './active-jobs/types';

export type { ActiveJobsState, PollActiveJobsOptions, StartedJobInput } from './active-jobs/types';
export { pollActiveJobs } from './active-jobs/polling';
export {
  getActiveJobsSessionEpoch,
  getHasActiveJobs,
  isTrackedJobPending,
  resetActiveJobsStore,
  setActiveJobsSnapshot,
  trackStartedJob,
} from './active-jobs/state';

export function useActiveJobs(): ActiveJob[] {
  return useSyncExternalStore(subscribeJobs, getActiveJobsSnapshot, getActiveJobsSnapshot);
}

export function useActiveJobsState(): ActiveJobsState {
  return useSyncExternalStore(
    subscribeJobs,
    getActiveJobsStateSnapshot,
    getActiveJobsStateSnapshot
  );
}

export function useJobAnnouncement(): string {
  return useSyncExternalStore(
    subscribeAnnouncement,
    getJobAnnouncementSnapshot,
    getJobAnnouncementSnapshot
  );
}
