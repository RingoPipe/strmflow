import type { ActiveJob } from '../../types/common';

export interface TrackedJobSnapshot {
  kind: string;
  targetName: string;
  actionLabel: string;
  state: ActiveJob['state'];
}

export interface ActiveJobsState {
  activeJobs: ActiveJob[];
  jobsFetchedAt: number;
}

export interface PollActiveJobsOptions {
  signal?: AbortSignal;
  onCompletedJobs?: (completedKinds: string[]) => void;
}

export interface StartedJobInput {
  id: string;
  kind: string;
  targetName: string;
  actionLabel: string;
  state?: ActiveJob['state'];
}

export interface JobTransitionResult {
  nextJobsMap: Map<string, TrackedJobSnapshot>;
  transitionMessages: string[];
  completedKinds: string[];
  signature: string;
}
