import type { SyncTask } from '../../../../types/tasks';
import { FieldInput, FieldSelect, FormField } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import type { SyncCloudFormFields, SyncCloudState } from '../useSyncCloudModal';

export function SyncCloudTargetSection({
  driveTasks,
  state,
  onTaskSelect,
  setField,
}: {
  driveTasks: SyncTask[];
  state: SyncCloudState;
  onTaskSelect: (taskId: string) => void;
  setField: <K extends keyof SyncCloudFormFields>(field: K, value: SyncCloudFormFields[K]) => void;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-border-subtle bg-surface-subtle/70 p-3.5">
      <FormField label="关联同步任务">
        <FieldSelect
          value={state.taskId}
          onChange={(e) => onTaskSelect(e.target.value)}
          className={selectCls}
        >
          <option value="">-- 不关联任务，使用自定义参数 --</option>
          {driveTasks.map((t) => (
            <option key={t.id} value={t.id}>
              {t.name} → {t.strm_output_dir}
            </option>
          ))}
        </FieldSelect>
      </FormField>
      <FormField
        label={`生成到哪个本地目录${state.taskId ? '（留空沿用任务输出目录）' : '（必填）'}`}
      >
        <FieldInput
          value={state.outputDir}
          onChange={(e) => setField('outputDir', e.target.value)}
          placeholder={
            state.taskId
              ? '留空自动写入任务输出目录，填路径则改输出到该处'
              : '/Media/strm/自定义目录'
          }
          className={`${inputCls} font-mono`}
        />
      </FormField>
      <FormField
        label={`写入 .strm 内的挂载路径前缀${state.taskId ? '（留空自动按任务映射计算）' : ''}`}
      >
        <FieldInput
          value={state.localMountRoot}
          onChange={(e) => setField('localMountRoot', e.target.value)}
          placeholder={
            state.taskId
              ? '留空沿用任务映射路径（如 /Media/cloud/my-drive/动漫）'
              : '/Media/cloud/my-drive'
          }
          className={`${inputCls} font-mono`}
        />
      </FormField>
      <div className="flex flex-wrap items-end gap-4 pb-1.5">
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={state.notifyEmby}
            onChange={(e) => setField('notifyEmby', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          同步后刷 Emby
        </label>
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={state.notifyRclone}
            onChange={(e) => setField('notifyRclone', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          同步后刷 Rclone
        </label>
      </div>
    </div>
  );
}
