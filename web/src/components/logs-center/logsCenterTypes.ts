import type { SyncExecutionStats } from '../../types/tasks';

export type LogsNotifyFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export type LogsCenterMode = 'logs' | 'records';

export type RecordTabKey = 'batches' | 'media';

export type MediaKindFilter = 'ALL' | 'added' | 'deleted';

export interface ExecutionDetailItem {
  ts: string;
  st: SyncExecutionStats;
}

export interface ExecutionSummaryStats {
  effectiveCount: number;
  hiddenEmptyCount: number;
  created: number;
  updated: number;
  deleted: number;
  gc: number;
}
