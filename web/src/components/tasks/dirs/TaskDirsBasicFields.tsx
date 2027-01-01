import type { AppConfig } from '../../../types/config';
import { isOpenListDrive, type DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import { type TaskFieldErrors, getMissingMountCheckError } from '../useTaskEditor';
import { switchTaskDrive, updateLocalMountRoot } from './taskDirsHelpers';

export interface TaskDirsBasicFieldsProps {
  editing: SyncTask;
  drives: DriveRecord[];
  config: AppConfig;
  fieldErrors: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
}

export function TaskDirsBasicFields({
  editing,
  drives,
  config,
  fieldErrors,
  onChange,
}: TaskDirsBasicFieldsProps) {
  const rawMountCheckId = editing.mount_check_group_id || '';
  const trimmedMountCheckId = rawMountCheckId.trim();
  const missingMountCheckError = getMissingMountCheckError(rawMountCheckId, config.mount_checks);
  const hasMissingMountCheck = Boolean(missingMountCheckError);
  const mountCheckError = fieldErrors.mount_check_group_id ?? missingMountCheckError;

  return (
    <>
      <FormRow label="任务名称" required error={fieldErrors.name}>
        <FieldInput
          value={editing.name}
          onChange={(e) => onChange({ ...editing, name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="目标网盘" tip="留空则作为纯本地挂载盘目录扫描任务">
        <FieldSelect
          value={editing.drive_id}
          onChange={(e) => {
            const nextId = e.target.value;
            const selected = drives.find((d) => d.drive_id === nextId);
            onChange(switchTaskDrive(editing, nextId, selected));
          }}
          className={selectCls}
        >
          <option value="">纯本地目录扫描 (不绑定网盘)</option>
          {drives.map((d) => (
            <option key={d.drive_id} value={d.drive_id}>
              {isOpenListDrive(d) ? '[OpenList] ' : ''}
              {d.drive_name} ({(d.total_nodes ?? 0).toLocaleString()} 节点)
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow
        label="STRM 输出根目录"
        required
        error={fieldErrors.strm_output_dir}
        tip="本地存放生成的 .strm 与元数据的主目录"
      >
        <FieldInput
          value={editing.strm_output_dir}
          onChange={(e) => onChange({ ...editing, strm_output_dir: e.target.value })}
          placeholder="/Media/strm/Anime"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="本地挂载根目录"
        error={fieldErrors.local_mount_root}
        tip="本地模式填写挂载根路径；若每行目录映射留空独立挂载路径，将自动拼接云端相对路径"
      >
        <FieldInput
          value={editing.local_mount_root}
          onChange={(e) => onChange(updateLocalMountRoot(editing, e.target.value))}
          placeholder="可选，如 /mnt/rclone/gd"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="掉盘检测组" error={mountCheckError}>
        <FieldSelect
          value={rawMountCheckId}
          onChange={(e) => onChange({ ...editing, mount_check_group_id: e.target.value })}
          className={selectCls}
        >
          <option value="">不启用</option>
          {hasMissingMountCheck && (
            <option value={rawMountCheckId}>已删除的检测组 ({trimmedMountCheckId})</option>
          )}
          {config.mount_checks.map((m) => (
            <option key={m.id} value={m.id}>
              {m.name}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
    </>
  );
}
