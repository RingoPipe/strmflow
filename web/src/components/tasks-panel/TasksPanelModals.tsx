import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import { createRetryableLazy } from '../shell/retryableLazy';
import type { useTaskEditor } from '../tasks/useTaskEditor';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { LazyModalSlot } from '../ui/LazyModalSlot';

const taskReportModalLoader = createRetryableLazy(() =>
  import('../tasks/TaskReportModal').then((m) => ({ default: m.TaskReportModal }))
);
const taskConfiguratorModalLoader = createRetryableLazy(() =>
  import('../tasks/TaskConfiguratorModal').then((m) => ({ default: m.TaskConfiguratorModal }))
);
const taskDirPickerModalLoader = createRetryableLazy(() =>
  import('../tasks/TaskDirPickerModal').then((m) => ({ default: m.TaskDirPickerModal }))
);

interface TasksPanelModalsProps {
  editor: ReturnType<typeof useTaskEditor>;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  config: AppConfig;
  onOpenDriveDuplicates: (driveId: string) => void;
}

export function TasksPanelModals({
  editor,
  drives,
  pools,
  accounts,
  config,
  onOpenDriveDuplicates,
}: TasksPanelModalsProps) {
  return (
    <>
      <LazyModalPresence data={editor.report}>
        {(report, open) => (
          <LazyModalSlot
            loader={taskReportModalLoader}
            open={open}
            label="同步运行结果"
            contextDescription="当前任务列表状态已保留"
            onClose={() => editor.setReport(null)}
            render={(TaskReportModal) => (
              <TaskReportModal
                open={open}
                report={report}
                taskForReport={editor.taskForReport}
                onClose={() => editor.setReport(null)}
                onOpenDriveDuplicates={onOpenDriveDuplicates}
                onRunTask={editor.runTask}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={editor.editing}>
        {(editing, open) => (
          <LazyModalSlot
            loader={taskConfiguratorModalLoader}
            open={open}
            label={editing.id ? '编辑同步任务' : '新建同步任务'}
            contextDescription="当前任务列表与筛选状态已保留"
            onClose={() => !editor.saving && editor.setEditing(null)}
            render={(TaskConfiguratorModal) => (
              <TaskConfiguratorModal
                open={open}
                editing={editing}
                editTab={editor.editTab}
                dirty={editor.isDirty}
                saving={editor.saving}
                fieldErrors={editor.fieldErrors}
                drives={drives}
                pools={pools}
                accounts={accounts}
                config={config}
                onTabChange={editor.setEditTab}
                onChange={editor.setEditing}
                onSetMappings={editor.setMappingsOnEditing}
                onOpenDirPicker={(driveId) => editor.setPickerDriveId(driveId)}
                onSave={editor.saveEditing}
                onClose={() => editor.setEditing(null)}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={
          editor.pickerDriveId && editor.editing
            ? {
                driveId: editor.pickerDriveId,
                driveName: editor.pickerDrive?.drive_name || editor.pickerDriveId,
              }
            : null
        }
      >
        {(picker, open) => (
          <LazyModalSlot
            loader={taskDirPickerModalLoader}
            open={open}
            label="选择云端目录"
            contextDescription="当前任务配置表单已保留"
            onClose={() => editor.setPickerDriveId(null)}
            render={(TaskDirPickerModal) => (
              <TaskDirPickerModal
                open={open}
                driveId={picker.driveId}
                driveName={picker.driveName}
                onConfirm={editor.confirmPickedDirs}
                onClose={() => editor.setPickerDriveId(null)}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
