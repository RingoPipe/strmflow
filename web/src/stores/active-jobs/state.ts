import type { ActiveJob } from '../../types/common';
import { computeJobsTransition } from './transitions';
import type { ActiveJobsState, StartedJobInput, TrackedJobSnapshot } from './types';

let activeJobsSnapshot: ActiveJob[] = [];
let jobsFetchedAtSnapshot = Date.now();
let activeJobsStateSnapshot: ActiveJobsState = {
  activeJobs: activeJobsSnapshot,
  jobsFetchedAt: jobsFetchedAtSnapshot,
};
let hasActiveJobsSnapshot = false;
let jobAnnouncementSnapshot = '';

let sessionEpoch = 0;
let reqSeq = 0;
let prevActiveJobsMap = new Map<string, TrackedJobSnapshot>();
let prevJobsSig = '';

const jobsListeners = new Set<() => void>();
const announcementListeners = new Set<() => void>();

function emitJobs() {
  for (const listener of Array.from(jobsListeners)) {
    listener();
  }
}

function emitAnnouncement() {
  for (const listener of Array.from(announcementListeners)) {
    listener();
  }
}

export function nextPollRequestSeq(): number {
  return ++reqSeq;
}

export function isStalePollRequestSeq(seq: number): boolean {
  return seq < reqSeq;
}

export function applyJobsSnapshot(jobs: ActiveJob[]): string[] {
  const { nextJobsMap, transitionMessages, completedKinds, signature } = computeJobsTransition(
    prevActiveJobsMap,
    jobs
  );

  prevActiveJobsMap = nextJobsMap;

  if (transitionMessages.length > 0) {
    const nextAnnouncement = transitionMessages.join('；');
    if (nextAnnouncement !== jobAnnouncementSnapshot) {
      jobAnnouncementSnapshot = nextAnnouncement;
      emitAnnouncement();
    }
  }

  if (signature !== prevJobsSig || completedKinds.length > 0) {
    prevJobsSig = signature;
    activeJobsSnapshot = jobs;
    jobsFetchedAtSnapshot = Date.now();
    activeJobsStateSnapshot = {
      activeJobs: activeJobsSnapshot,
      jobsFetchedAt: jobsFetchedAtSnapshot,
    };
    emitJobs();
  }

  hasActiveJobsSnapshot = jobs.length > 0;

  return completedKinds;
}

export function trackStartedJob(job: StartedJobInput): void {
  if (!job.id) {
    return;
  }
  reqSeq += 1;
  if (!prevActiveJobsMap.has(job.id)) {
    prevActiveJobsMap.set(job.id, {
      kind: job.kind,
      targetName: job.targetName,
      actionLabel: job.actionLabel,
      state: job.state ?? 'running',
    });
  }
}

export function setActiveJobsSnapshot(jobs: ActiveJob[]): string[] {
  reqSeq += 1;
  return applyJobsSnapshot(jobs);
}

export function getActiveJobsSessionEpoch(): number {
  return sessionEpoch;
}

export function isTrackedJobPending(jobId: string): boolean {
  return Boolean(jobId) && prevActiveJobsMap.has(jobId);
}

export function getHasActiveJobs(): boolean {
  return hasActiveJobsSnapshot;
}

export function resetActiveJobsStore(): void {
  const hadJobs = activeJobsSnapshot.length > 0 || prevJobsSig !== '';
  const hadAnnouncement = jobAnnouncementSnapshot !== '';

  sessionEpoch += 1;
  reqSeq += 1;
  prevActiveJobsMap = new Map();
  prevJobsSig = '';
  activeJobsSnapshot = [];
  jobsFetchedAtSnapshot = Date.now();
  activeJobsStateSnapshot = {
    activeJobs: activeJobsSnapshot,
    jobsFetchedAt: jobsFetchedAtSnapshot,
  };
  hasActiveJobsSnapshot = false;
  jobAnnouncementSnapshot = '';

  if (hadJobs) emitJobs();
  if (hadAnnouncement) emitAnnouncement();
}

export function subscribeJobs(listener: () => void) {
  jobsListeners.add(listener);
  return () => {
    jobsListeners.delete(listener);
  };
}

export function subscribeAnnouncement(listener: () => void) {
  announcementListeners.add(listener);
  return () => {
    announcementListeners.delete(listener);
  };
}

export function getActiveJobsSnapshot(): ActiveJob[] {
  return activeJobsSnapshot;
}

export function getActiveJobsStateSnapshot(): ActiveJobsState {
  return activeJobsStateSnapshot;
}

export function getJobAnnouncementSnapshot(): string {
  return jobAnnouncementSnapshot;
}
