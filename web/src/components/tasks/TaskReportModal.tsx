import type { SyncTriggerMode } from '../../types/config';
import type {
  DuplicateStrmConflict,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
} from '../../types/tasks';
import { Modal } from '../ui/Modal';
import { TaskReportDuplicateConflictsSection } from './report/TaskReportDuplicateConflictsSection';
import { TaskReportFooter } from './report/TaskReportFooter';
import { TaskReportMetricsGrid } from './report/TaskReportMetricsGrid';
import { TaskReportOversizedMetaSection } from './report/TaskReportOversizedMetaSection';
import { TaskReportSampleActions } from './report/TaskReportSampleActions';
import { groupDuplicateConflicts } from './report/taskReportHelpers';

export function TaskReportModal({
  open = true,
  report,
  taskForReport,
  onClose,
  onOpenDriveDuplicates,
  onRunTask,
}: {
  open?: boolean;
  report: SyncExecutionStats;
  taskForReport: SyncTask | null;
  onClose: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onRunTask: (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy?: DuplicateStrmPolicy
  ) => Promise<void>;
}) {
  const dupConflicts: DuplicateStrmConflict[] = report.duplicate_conflicts || [];
  const dupSkippedCount = report.duplicate_conflicts_skipped ?? 0;
  const oversizedItems = report.oversized_meta_items || [];
  const oversizedSkippedCount = report.meta_oversize_skipped ?? oversizedItems.length;
  const groupedConflicts = groupDuplicateConflicts(dupConflicts);

  return (
    <Modal
      open={open}
      title={`运行结果 - ${report.task_name} (${report.dry_run ? '演练' : report.mode})`}
      widthCls={dupConflicts.length > 0 || oversizedItems.length > 0 ? 'max-w-3xl' : 'max-w-2xl'}
      onClose={onClose}
      footer={
        dupConflicts.length > 0 ? (
          <TaskReportFooter
            taskForReport={taskForReport}
            dupSkippedCount={dupSkippedCount}
            onClose={onClose}
            onOpenDriveDuplicates={onOpenDriveDuplicates}
            onRunTask={onRunTask}
          />
        ) : undefined
      }
    >
      <div className="space-y-3">
        <TaskReportMetricsGrid
          report={report}
          dupSkippedCount={dupSkippedCount}
          oversizedSkippedCount={oversizedSkippedCount}
        />

        {dupConflicts.length > 0 && (
          <TaskReportDuplicateConflictsSection
            totalConflicts={dupConflicts.length}
            dupSkippedCount={dupSkippedCount}
            groupedConflicts={groupedConflicts}
          />
        )}

        {oversizedItems.length > 0 && (
          <TaskReportOversizedMetaSection
            oversizedItems={oversizedItems}
            oversizedSkippedCount={oversizedSkippedCount}
          />
        )}

        <TaskReportSampleActions sampleActions={report.sample_actions} />
      </div>
    </Modal>
  );
}
