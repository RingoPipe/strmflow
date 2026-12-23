import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { buildJobsSignature, computeJobsTransition } from './transitions';
import type { TrackedJobSnapshot } from './types';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'sync',
    target_id: 'task-1',
    target_name: 'Movies Sync',
    action_label: '同步',
    phase: 'scanning',
    processed: 5,
    total: 10,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 3,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('active-jobs/transitions', () => {
  it('builds a stable signature including optional total', () => {
    const jobs = [
      makeJob({ id: 'a', state: 'running', phase: 'scan', processed: 2, total: 8 }),
      makeJob({ id: 'b', state: 'paused', phase: 'copy', processed: 4, total: undefined }),
    ];
    expect(buildJobsSignature(jobs)).toBe('a|running|scan|2|8;b|paused|copy|4|');
  });

  it('announces newly observed running, paused, and cancelling jobs', () => {
    const prev = new Map<string, TrackedJobSnapshot>();
    const result = computeJobsTransition(prev, [
      makeJob({ id: 'j1', target_name: 'Movies', action_label: '同步', state: 'running' }),
      makeJob({ id: 'j2', target_name: 'Series', action_label: '整理', state: 'paused' }),
      makeJob({ id: 'j3', target_name: 'Anime', action_label: '清理', state: 'cancelling' }),
    ]);

    expect(result.transitionMessages).toEqual([
      '后台任务「Movies」同步已开始',
      '后台任务「Series」整理已暂停',
      '后台任务「Anime」正在停止',
    ]);
    expect(result.completedKinds).toEqual([]);
    expect(result.nextJobsMap.size).toBe(3);
  });

  it('announces state transitions and completed jobs', () => {
    const prev = new Map<string, TrackedJobSnapshot>([
      ['j1', { kind: 'sync', targetName: 'Movies', actionLabel: '同步', state: 'running' }],
      ['j2', { kind: 'sync', targetName: 'Series', actionLabel: '整理', state: 'paused' }],
      ['j3', { kind: 'cleanup', targetName: 'Anime', actionLabel: '清理', state: 'running' }],
      [
        'j4',
        { kind: 'approval_execute', targetName: 'Docs', actionLabel: '审批', state: 'running' },
      ],
    ]);

    const result = computeJobsTransition(prev, [
      makeJob({ id: 'j1', target_name: 'Movies', action_label: '同步', state: 'paused' }),
      makeJob({ id: 'j2', target_name: 'Series', action_label: '整理', state: 'running' }),
      makeJob({ id: 'j3', target_name: 'Anime', action_label: '清理', state: 'cancelling' }),
    ]);

    expect(result.transitionMessages).toEqual([
      '后台任务「Movies」已暂停',
      '后台任务「Series」已继续',
      '后台任务「Anime」正在停止',
      '后台任务「Docs」审批已完成',
    ]);
    expect(result.completedKinds).toEqual(['approval_execute']);
  });

  it('produces no transition messages when job state is unchanged', () => {
    const prev = new Map<string, TrackedJobSnapshot>([
      ['j1', { kind: 'sync', targetName: 'Movies', actionLabel: '同步', state: 'running' }],
    ]);

    const result = computeJobsTransition(prev, [
      makeJob({
        id: 'j1',
        target_name: 'Movies',
        action_label: '同步',
        state: 'running',
        processed: 9,
      }),
    ]);

    expect(result.transitionMessages).toEqual([]);
    expect(result.completedKinds).toEqual([]);
  });
});
