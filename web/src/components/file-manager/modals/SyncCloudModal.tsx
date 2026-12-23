import type { FmEntry } from '../../../types/filemanager';
import type { SyncTask } from '../../../types/tasks';
import { Modal } from '../../ui/Modal';
import { SyncCloudAdvancedSection } from './SyncCloudAdvancedSection';
import { SyncCloudFooter } from './sync-cloud/SyncCloudFooter';
import { SyncCloudMetaSection } from './sync-cloud/SyncCloudMetaSection';
import { SyncCloudPresetSelector } from './sync-cloud/SyncCloudPresetSelector';
import { SyncCloudTargetSection } from './sync-cloud/SyncCloudTargetSection';
import { useSyncCloudModal } from './useSyncCloudModal';

export function SyncCloudModal({
  open = true,
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onClose,
  onDone,
}: {
  open?: boolean;
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
}) {
  const {
    driveTasks,
    state,
    isDirty,
    setField,
    toggleAdvanced,
    applyPreset,
    handleTaskSelect,
    runSync,
  } = useSyncCloudModal({
    driveId,
    selectedItems,
    tasks,
    defaultOutputDir,
    onDone,
  });

  const canRun = Boolean(state.taskId || state.outputDir.trim());

  return (
    <Modal
      open={open}
      title={`同步到本地（已选 ${selectedItems.length} 项）`}
      widthCls="max-w-3xl"
      dirty={isDirty && !state.running}
      onClose={onClose}
      footer={({ requestClose }) => (
        <SyncCloudFooter
          running={state.running}
          canRun={canRun}
          onClose={onClose}
          requestClose={requestClose}
          onRunSync={(dryRun) => void runSync(dryRun)}
        />
      )}
    >
      <div className="space-y-4">
        <SyncCloudPresetSelector
          activePreset={state.preset}
          hasDriveTasks={driveTasks.length > 0}
          onSelectPreset={applyPreset}
        />

        <SyncCloudTargetSection
          driveTasks={driveTasks}
          state={state}
          onTaskSelect={handleTaskSelect}
          setField={setField}
        />

        <SyncCloudMetaSection state={state} setField={setField} />

        <SyncCloudAdvancedSection
          state={state}
          setField={setField}
          toggleAdvanced={toggleAdvanced}
        />
      </div>
    </Modal>
  );
}
