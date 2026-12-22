import { ExecutionRecordsView } from './logs-center/ExecutionRecordsView';
import { LiveLogsView } from './logs-center/LiveLogsView';
import type { LogsCenterMode } from './logs-center/logsCenterTypes';

export function LogsCenterPanel({ mode }: { mode: LogsCenterMode }) {
  if (mode === 'logs') {
    return <LiveLogsView />;
  }
  return <ExecutionRecordsView />;
}
