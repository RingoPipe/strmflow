import type { SyncTask } from '../../types/tasks';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { inputCls } from '../ui/styles';
import type { TaskFieldErrors } from './taskValidation';

function parseNonNegativeNumber(raw: string): number {
  const parsed = Number(raw);
  if (!Number.isFinite(parsed) || parsed <= 0) return 0;
  return parsed;
}

export function TaskFilterTab({
  editing,
  fieldErrors = {},
  onChange,
}: {
  editing: SyncTask;
  fieldErrors?: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
}) {
  return (
    <div className="space-y-1">
      <FormRow label="视频扩展名" fullWidth tip="分号分隔">
        <FieldInput
          value={editing.strm_exts}
          onChange={(e) => onChange({ ...editing, strm_exts: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="最小文件体积 (MB)"
        tip="小于该值的视频文件将跳过"
        error={fieldErrors.min_video_size_mb}
      >
        <FieldInput
          type="number"
          min={0}
          value={editing.min_video_size_mb}
          onChange={(e) =>
            onChange({
              ...editing,
              min_video_size_mb: parseNonNegativeNumber(e.target.value),
            })
          }
          className={`${inputCls} font-mono text-xs w-44`}
        />
      </FormRow>
      <FormRow label="排除关键词" fullWidth tip="路径包含任一关键词则跳过生成，分号分隔">
        <FieldInput
          value={editing.exclude_keywords}
          onChange={(e) => onChange({ ...editing, exclude_keywords: e.target.value })}
          placeholder="sample;预告;@eaDir"
          className={inputCls}
        />
      </FormRow>
      <FormRow label="过滤选项" fullWidth group>
        <div className="flex flex-wrap gap-6 pt-1">
          <Switch
            checked={editing.skip_bdmv_fragments}
            onChange={(v) => onChange({ ...editing, skip_bdmv_fragments: v })}
            label="跳过 BDMV/VIDEO_TS 原盘碎片"
          />
          <Switch
            checked={editing.force_overwrite_strm}
            onChange={(v) => onChange({ ...editing, force_overwrite_strm: v })}
            label="强制重写已有 STRM"
          />
        </div>
      </FormRow>
    </div>
  );
}
