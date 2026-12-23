import type { MetaConflictPolicy, MetaLocalOnlyPolicy } from '../../../types/config';
import type { SyncTask } from '../../../types/tasks';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';

interface TaskMetaPolicySectionProps {
  editing: SyncTask;
  onChange: (next: SyncTask) => void;
}

export function TaskMetaPolicySection({ editing, onChange }: TaskMetaPolicySectionProps) {
  return (
    <>
      <FormRow label="差异冲突处理" tip="本地与网盘同名元数据内容不一致时的策略">
        <FieldSelect
          value={editing.conflict_policy}
          onChange={(e) =>
            onChange({
              ...editing,
              conflict_policy: e.target.value as MetaConflictPolicy,
            })
          }
          className={selectCls}
        >
          <option value="keep_local">保留本地文件</option>
          <option value="cloud_overwrite">以网盘覆盖本地</option>
          <option value="newer_wins">保留修改时间较新者</option>
          <option value="local_upload">保留本地并上传覆盖网盘</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="本地独有元数据" tip="视频存在但仅本地有元数据时的处理策略">
        <FieldSelect
          value={editing.local_only_policy}
          onChange={(e) =>
            onChange({
              ...editing,
              local_only_policy: e.target.value as MetaLocalOnlyPolicy,
            })
          }
          className={selectCls}
        >
          <option value="keep_local">保留本地</option>
          <option value="keep_unless_cloud_deleted">仅网盘显式删除时跟随清理</option>
          <option value="delete_local">删除本地</option>
          <option value="upload_to_cloud">上传至网盘</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="元数据扩展名" fullWidth>
        <FieldInput
          value={editing.meta_exts}
          onChange={(e) => onChange({ ...editing, meta_exts: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="允许上传后缀" fullWidth>
        <FieldInput
          value={editing.upload_meta_whitelist}
          onChange={(e) => onChange({ ...editing, upload_meta_whitelist: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
    </>
  );
}
