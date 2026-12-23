import type { ActiveJob } from '../../types/common';
import type { JobTransitionResult, TrackedJobSnapshot } from './types';

export function buildJobsSignature(jobs: ActiveJob[]): string {
  return jobs.map((j) => `${j.id}|${j.state}|${j.phase}|${j.processed}|${j.total ?? ''}`).join(';');
}

export function computeJobsTransition(
  prevMap: Map<string, TrackedJobSnapshot>,
  jobs: ActiveJob[]
): JobTransitionResult {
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

  return {
    nextJobsMap,
    transitionMessages,
    completedKinds,
    signature: buildJobsSignature(jobs),
  };
}
