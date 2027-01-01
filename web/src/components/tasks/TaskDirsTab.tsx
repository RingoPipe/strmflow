import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../types/tasks';
import { TaskDirsBasicFields } from './dirs/TaskDirsBasicFields';
import { TaskFolderMappingsSection } from './dirs/TaskFolderMappingsSection';
import { getEffectiveMappings } from './taskFormHelpers';
import type { TaskFieldErrors } from './useTaskEditor';

export function TaskDirsTab({
  editing,
  drives,
  config,
  fieldErrors = {},
  onChange,
  onSetMappings,
  onOpenDirPicker,
}: {
  editing: SyncTask;
  drives: DriveRecord[];
  config: AppConfig;
  fieldErrors?: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
}) {
  const mappings = getEffectiveMappings(editing);
  const selectedDriveName =
    drives.find((d) => d.drive_id === editing.drive_id)?.drive_name ?? '';

  return (
    <div className="space-y-1">
      <TaskDirsBasicFields
        editing={editing}
        drives={drives}
        config={config}
        fieldErrors={fieldErrors}
        onChange={onChange}
      />
      <TaskFolderMappingsSection
        editing={editing}
        driveName={selectedDriveName}
        driveId={editing.drive_id}
        mappings={mappings}
        error={fieldErrors.folder_mappings}
        onSetMappings={onSetMappings}
        onOpenDirPicker={onOpenDirPicker}
      />
    </div>
  );
}
