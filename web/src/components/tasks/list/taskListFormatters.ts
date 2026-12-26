import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import { formatPerAccountLoad } from '../../../utils/streamCalibration';
import type { StatusFilterOption } from './tasksListTypes';

export function buildStatusFilterOptions(tasks: SyncTask[]): StatusFilterOption[] {
  const enabledCount = tasks.filter((x) => x.enabled).length;
  return [
    { key: 'all', label: `全部 (${tasks.length})` },
    { key: 'on', label: `启用 (${enabledCount})` },
    { key: 'off', label: `停用 (${tasks.length - enabledCount})` },
  ];
}

export function formatTaskShortStatus(lastStatus?: string | null): string {
  return !lastStatus || lastStatus.includes('可点击') ? '未运行' : lastStatus;
}

export function formatTaskSourceLabel(task: SyncTask, drive?: DriveRecord): string {
  return drive?.drive_name || (task.drive_id ? task.drive_id : '纯本地挂载目录');
}

export function formatTaskModeLabel(task: SyncTask): string {
  return task.strm_mode === 'local'
    ? '本地路径'
    : `${(task.cloud_link_type || 'cloud').toUpperCase()} 直链`;
}

export function formatTaskScheduleLabel(task: SyncTask): string {
  return (
    [
      task.realtime_webhook_enabled && 'Webhook',
      task.poll_interval_seconds > 0 && `${task.poll_interval_seconds}s轮询`,
    ]
      .filter(Boolean)
      .join(' + ') || '手动触发'
  );
}

export function formatMetaDownloadTooltip({
  isAutoConc,
  isLocalMeta,
  effMetaConc,
  dlRecCap,
  accountCount,
}: {
  isAutoConc: boolean;
  isLocalMeta: boolean;
  effMetaConc: number;
  dlRecCap: number;
  accountCount: number;
}): string {
  if (isAutoConc) {
    return `元数据下载流自动适配：${
      isLocalMeta
        ? '本地挂载模式温和 4 流'
        : `Drive API 当前自动 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流 · 均摊 ${formatPerAccountLoad(effMetaConc, accountCount)}）`
    }`;
  }
  return `元数据下载流手动指定为 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流）`;
}
