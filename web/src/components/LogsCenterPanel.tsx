import { ExecutionRecordsView } from './logs-center/ExecutionRecordsView';
import { LiveLogsView } from './logs-center/LiveLogsView';
import type { LogsCenterMode, LogsNotifyFn } from './logs-center/logsCenterTypes';

export function LogsCenterPanel({ mode, notify }: { mode: LogsCenterMode; notify: LogsNotifyFn }) {
  if (mode === 'logs') {
    return <LiveLogsView notify={notify} />;
  }
  return <ExecutionRecordsView notify={notify} />;
}
