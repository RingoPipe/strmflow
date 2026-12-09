import type { AppConfig, DriveRecord, SyncTask } from '../../types';

export type WorkflowNotifyFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export type WorkflowRightMode = 'inspector' | 'runs';

export interface WorkflowsPanelProps {
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onTriggerJobPoll: () => void;
  notify: WorkflowNotifyFn;
}
