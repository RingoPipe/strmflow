import { useSyncExternalStore } from 'react';
import { authApi } from '../api/auth';
import { isAbortError } from '../api/client';
import type { ActiveJob } from '../types';

interface TrackedJobSnapshot {
  kind: string;
  targetName: string;
  actionLabel: string;
  state: ActiveJob['state'];
}

export interface ActiveJobsState {
  activeJobs: ActiveJob[];
  jobsFetchedAt: number;
}

let activeJobsSnapshot: ActiveJob[] = [];
let jobsFetchedAtSnapshot = Date.now();
let activeJobsStateSnapshot: ActiveJobsState = {
  activeJobs: activeJobsSnapshot,
  jobsFetchedAt: jobsFetchedAtSnapshot,
};
let hasActiveJobsSnapshot = false;
let jobAnnouncementSnapshot = '';

let reqSeq = 0;
let prevActiveJobsMap = new Map<string, TrackedJobSnapshot>();
let prevJobsSig = '';

const jobsListeners = new Set<() => void>();
const hasActiveJobsListeners = new Set<() => void>();
const announcementListeners = new Set<() => void>();

function emitJobs() {
  for (const listener of jobsListeners) {
    listener();
  }
}

function emitHasActiveJobs() {
  for (const listener of hasActiveJobsListeners) {
    listener();
  }
}

function emitAnnouncement() {
  for (const listener of announcementListeners) {
    listener();
  }
}

function applyJobsSnapshot(jobs: ActiveJob[]): string[] {
  const prevMap = prevActiveJobsMap;
  const nextJobsMap = new Map<string, TrackedJobSnapshot>(
    jobs.map((j) => [
      j.id,
      {
        kind: j.kind,
        targetName: j.target_name,
        actionLabel: j.action_label,
        state: j.state,
      },
    ])
  );

  const transitionMessages: string[] = [];
  for (const j of jobs) {
    const prev = prevMap.get(j.id);
    if (!prev) {
      if (j.state === 'paused') {
        transitionMessages.push(`后台任务「${j.target_name}」${j.action_label}已暂停`);
      } else if (j.state === 'cancelling') {
        transitionMessages.push(`后台任务「${j.target_name}」正在停止`);
      } else {
        transitionMessages.push(`后台任务「${j.target_name}」${j.action_label}已开始`);
      }
    } else if (prev.state !== j.state) {
      if (j.state === 'paused') {
        transitionMessages.push(`后台任务「${j.target_name}」已暂停`);
      } else if (j.state === 'cancelling') {
        transitionMessages.push(`后台任务「${j.target_name}」正在停止`);
      } else if (prev.state === 'paused' && j.state === 'running') {
        transitionMessages.push(`后台任务「${j.target_name}」已继续`);
      }
    }
  }

  const completedKinds: string[] = [];
  for (const [oldId, oldJob] of prevMap.entries()) {
    if (!nextJobsMap.has(oldId)) {
      completedKinds.push(oldJob.kind);
      transitionMessages.push(`后台任务「${oldJob.targetName}」${oldJob.actionLabel}已完成`);
    }
  }

  prevActiveJobsMap = nextJobsMap;

  if (transitionMessages.length > 0) {
    const nextAnnouncement = transitionMessages.join('；');
    if (nextAnnouncement !== jobAnnouncementSnapshot) {
      jobAnnouncementSnapshot = nextAnnouncement;
      emitAnnouncement();
    }
  }

  const sig = jobs
    .map((j) => `${j.id}|${j.state}|${j.phase}|${j.processed}|${j.total ?? ''}`)
    .join(';');
  if (sig !== prevJobsSig) {
    prevJobsSig = sig;
    activeJobsSnapshot = jobs;
    jobsFetchedAtSnapshot = Date.now();
    activeJobsStateSnapshot = {
      activeJobs: activeJobsSnapshot,
      jobsFetchedAt: jobsFetchedAtSnapshot,
    };
    emitJobs();
  }

  const nextHasActive = jobs.length > 0;
  if (nextHasActive !== hasActiveJobsSnapshot) {
    hasActiveJobsSnapshot = nextHasActive;
    emitHasActiveJobs();
  }

  return completedKinds;
}

export async function pollActiveJobs(options: {
  signal?: AbortSignal;
  onUnauthorized?: () => void;
  onCompletedJobs?: (completedKinds: string[]) => void;
}): Promise<void> {
  const seq = ++reqSeq;
  try {
    const jobs = await authApi.listActiveJobs({ signal: options.signal });
    if (seq < reqSeq || options.signal?.aborted) {
      return;
    }
    const completedKinds = applyJobsSnapshot(jobs);
    if (completedKinds.length > 0) {
      options.onCompletedJobs?.(completedKinds);
    }
  } catch (err: unknown) {
    if (isAbortError(err)) return;
    if ((err as { message?: string })?.message === 'UNAUTHORIZED') {
      options.onUnauthorized?.();
    }
  }
}

export function setActiveJobsSnapshot(jobs: ActiveJob[]): string[] {
  return applyJobsSnapshot(jobs);
}

export function getHasActiveJobs(): boolean {
  return hasActiveJobsSnapshot;
}

export function resetActiveJobsStore(): void {
  const hadJobs = activeJobsSnapshot.length > 0 || prevJobsSig !== '';
  const hadActiveFlag = hasActiveJobsSnapshot;
  const hadAnnouncement = jobAnnouncementSnapshot !== '';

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
  if (hadActiveFlag) emitHasActiveJobs();
  if (hadAnnouncement) emitAnnouncement();
}

function subscribeJobs(listener: () => void) {
  jobsListeners.add(listener);
  return () => {
    jobsListeners.delete(listener);
  };
}

function subscribeHasActiveJobs(listener: () => void) {
  hasActiveJobsListeners.add(listener);
  return () => {
    hasActiveJobsListeners.delete(listener);
  };
}

function subscribeAnnouncement(listener: () => void) {
  announcementListeners.add(listener);
  return () => {
    announcementListeners.delete(listener);
  };
}

function getActiveJobsSnapshot(): ActiveJob[] {
  return activeJobsSnapshot;
}

function getActiveJobsStateSnapshot(): ActiveJobsState {
  return activeJobsStateSnapshot;
}

function getJobAnnouncementSnapshot(): string {
  return jobAnnouncementSnapshot;
}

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

export function useHasActiveJobs(): boolean {
  return useSyncExternalStore(subscribeHasActiveJobs, getHasActiveJobs, getHasActiveJobs);
}

export function useJobAnnouncement(): string {
  return useSyncExternalStore(
    subscribeAnnouncement,
    getJobAnnouncementSnapshot,
    getJobAnnouncementSnapshot
  );
}
