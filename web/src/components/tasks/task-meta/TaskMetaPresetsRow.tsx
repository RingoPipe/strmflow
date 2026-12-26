import type { SyncTask } from '../../../types/tasks';
import { FormRow } from '../../ui/FormControls';
import { btnSecondaryCls } from '../../ui/styles';
import { TASK_META_PRESETS } from './taskMetaPresets';

interface TaskMetaPresetsRowProps {
  editing: SyncTask;
  onChange: (next: SyncTask) => void;
}

export function TaskMetaPresetsRow({ editing, onChange }: TaskMetaPresetsRowProps) {
  return (
    <FormRow label="快速预设" fullWidth group>
      <div className="flex flex-wrap gap-2">
        {TASK_META_PRESETS.map((preset) => {
          const isActive =
            editing.download_missing_meta === preset.patch.download_missing_meta &&
            editing.conflict_policy === preset.patch.conflict_policy &&
            editing.local_only_policy === preset.patch.local_only_policy;
          return (
            <button
              key={preset.label}
              type="button"
              aria-pressed={isActive}
              onClick={() => onChange({ ...editing, ...preset.patch })}
              className={btnSecondaryCls}
            >
              {preset.label}
            </button>
          );
        })}
      </div>
    </FormRow>
  );
}
