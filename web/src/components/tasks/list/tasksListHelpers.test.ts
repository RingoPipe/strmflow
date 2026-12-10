import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../../types';
import { makeAccount, makeDrive, makePool, makeTask } from '../../../test/fixtures';
import {
  buildStatusFilterOptions,
  computeDryRunMenuPosition,
  deriveTaskRowState,
  findActiveJobForTask,
  formatMetaDownloadTooltip,
  formatTaskModeLabel,
  formatTaskScheduleLabel,
  formatTaskShortStatus,
  formatTaskSourceLabel,
} from './tasksListHelpers';

function makeActiveJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'task_sync',
    target_id: 'task-1',
    target_name: 'Movies Sync',
    action_label: '树同步',
    phase: '扫描中',
    processed: 10,
    total: 100,
    started_at: '2026-01-01T00:00:00Z',
    state: 'running',
    can_cancel: true,
    ...overrides,
  };
}

describe('tasksListHelpers', () => {
  describe('buildStatusFilterOptions', () => {
    it('computes counts for all, enabled, and disabled tasks', () => {
      const tasks = [
        makeTask({ id: 't1', enabled: true }),
        makeTask({ id: 't2', enabled: false }),
        makeTask({ id: 't3', enabled: true }),
      ];

      expect(buildStatusFilterOptions(tasks)).toEqual([
        { key: 'all', label: '全部 (3)' },
        { key: 'on', label: '启用 (2)' },
        { key: 'off', label: '停用 (1)' },
      ]);
    });
  });

  describe('findActiveJobForTask', () => {
    it('matches task_sync job by task id', () => {
      const task = makeTask({ id: 'task-42', drive_id: 'drv-1' });
      const job = makeActiveJob({ id: 'j-sync', kind: 'task_sync', target_id: 'task-42' });

      expect(findActiveJobForTask(task, [job])).toEqual(job);
    });

    it('matches drive_incremental job by drive_id when drive_id is non-empty', () => {
      const task = makeTask({ id: 'task-42', drive_id: 'drv-9' });
      const job = makeActiveJob({ id: 'j-inc', kind: 'drive_incremental', target_id: 'drv-9' });

      expect(findActiveJobForTask(task, [job])).toEqual(job);
    });

    it('does not match drive_incremental job when task has no drive_id', () => {
      const task = makeTask({ id: 'task-local', drive_id: '' });
      const job = makeActiveJob({ id: 'j-inc', kind: 'drive_incremental', target_id: '' });

      expect(findActiveJobForTask(task, [job])).toBeUndefined();
    });
  });

  describe('formatting helpers', () => {
    it('formats short status with fallback for empty or prompt strings', () => {
      expect(formatTaskShortStatus('')).toBe('未运行');
      expect(formatTaskShortStatus(null)).toBe('未运行');
      expect(formatTaskShortStatus('尚未同步，可点击右侧按钮运行')).toBe('未运行');
      expect(formatTaskShortStatus('成功: +12 / -1')).toBe('成功: +12 / -1');
    });

    it('formats source label from drive name, drive_id fallback, or local mount', () => {
      const drive = makeDrive({ drive_id: 'drv-1', drive_name: '4K Shared Drive' });
      expect(formatTaskSourceLabel(makeTask({ drive_id: 'drv-1' }), drive)).toBe('4K Shared Drive');
      expect(formatTaskSourceLabel(makeTask({ drive_id: 'drv-orphan' }), undefined)).toBe(
        'drv-orphan'
      );
      expect(formatTaskSourceLabel(makeTask({ drive_id: '' }), undefined)).toBe('纯本地挂载目录');
    });

    it('formats mode label for local and cloud link types', () => {
      expect(formatTaskModeLabel(makeTask({ strm_mode: 'local' }))).toBe('本地路径');
      expect(formatTaskModeLabel(makeTask({ strm_mode: 'cloud', cloud_link_type: 'alist' }))).toBe(
        'ALIST 直链'
      );
    });

    it('formats schedule label across webhook, polling, and manual combinations', () => {
      expect(
        formatTaskScheduleLabel(
          makeTask({ realtime_webhook_enabled: true, poll_interval_seconds: 300 })
        )
      ).toBe('Webhook + 300s轮询');
      expect(
        formatTaskScheduleLabel(
          makeTask({ realtime_webhook_enabled: true, poll_interval_seconds: 0 })
        )
      ).toBe('Webhook');
      expect(
        formatTaskScheduleLabel(
          makeTask({ realtime_webhook_enabled: false, poll_interval_seconds: 600 })
        )
      ).toBe('600s轮询');
      expect(
        formatTaskScheduleLabel(
          makeTask({ realtime_webhook_enabled: false, poll_interval_seconds: 0 })
        )
      ).toBe('手动触发');
    });

    it('formats meta download tooltips for auto local, auto drive_api, and manual modes', () => {
      expect(
        formatMetaDownloadTooltip({
          isAutoConc: true,
          isLocalMeta: true,
          effMetaConc: 4,
          dlRecCap: 8,
          accountCount: 1,
        })
      ).toBe('元数据下载流自动适配：本地挂载模式温和 4 流');

      expect(
        formatMetaDownloadTooltip({
          isAutoConc: true,
          isLocalMeta: false,
          effMetaConc: 6,
          dlRecCap: 12,
          accountCount: 2,
        })
      ).toContain('Drive API 当前自动 6 流（推荐上限 12 流 · 均摊');

      expect(
        formatMetaDownloadTooltip({
          isAutoConc: false,
          isLocalMeta: false,
          effMetaConc: 10,
          dlRecCap: 12,
          accountCount: 2,
        })
      ).toBe('元数据下载流手动指定为 10 流（推荐上限 12 流）');
    });
  });

  describe('computeDryRunMenuPosition', () => {
    it('positions menu below trigger aligned to right edge within viewport bounds', () => {
      expect(
        computeDryRunMenuPosition(
          { right: 500, bottom: 200 },
          { innerWidth: 1280, innerHeight: 800 }
        )
      ).toEqual({ top: 204, left: 336 });
    });

    it('clamps left and top within safe viewport margins', () => {
      expect(
        computeDryRunMenuPosition(
          { right: 50, bottom: 750 },
          { innerWidth: 1000, innerHeight: 800 }
        )
      ).toEqual({ top: 670, left: 8 });

      expect(
        computeDryRunMenuPosition(
          { right: 1200, bottom: 100 },
          { innerWidth: 1000, innerHeight: 800 }
        )
      ).toEqual({ top: 104, left: 828 });
    });
  });

  describe('deriveTaskRowState', () => {
    it('resolves pool binding, auto concurrency, and runningTaskId busy flag', () => {
      const accounts = [
        makeAccount({ id: 'sa-1', auth_type: 'service_account', sa_project_id: 'proj-1' }),
        makeAccount({ id: 'sa-2', auth_type: 'service_account', sa_project_id: 'proj-1' }),
      ];
      const pool = makePool({ id: 'pool-1', name: 'Media Pool', account_ids: ['sa-1', 'sa-2'] });
      const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', pool_id: 'pool-1' });
      const task = makeTask({ id: 'task-1', drive_id: 'drv-1', num_threads: 0 });

      const derived = deriveTaskRowState({
        task,
        drives: [drive],
        pools: [pool],
        accounts,
        activeJobs: [],
        runningTaskId: 'task-1',
      });

      expect(derived.boundPool?.name).toBe('Media Pool');
      expect(derived.poolSize).toBe(2);
      expect(derived.isAutoConc).toBe(true);
      expect(derived.effMetaConc).toBeGreaterThan(0);
      expect(derived.isTaskBusy).toBe(true);
      expect(derived.sourceLabel).toBe('Movies TD');
    });

    it('uses manual num_threads when specified', () => {
      const task = makeTask({ id: 'task-2', num_threads: 9, last_status: '完成' });
      const derived = deriveTaskRowState({
        task,
        drives: [makeDrive()],
        pools: [],
        accounts: [makeAccount()],
        activeJobs: [],
        runningTaskId: '',
      });

      expect(derived.isAutoConc).toBe(false);
      expect(derived.effMetaConc).toBe(9);
      expect(derived.isTaskBusy).toBe(false);
      expect(derived.shortStatus).toBe('完成');
    });
  });
});
