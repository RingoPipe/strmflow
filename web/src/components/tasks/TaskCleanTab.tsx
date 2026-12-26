import type { SyncTask } from '../../types/tasks';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { inputCls } from '../ui/styles';
import type { TaskFieldErrors } from './taskValidation';

const MAX_DELETE_COUNT_UPPER = 1_000_000;

function parseMaxDeleteCount(raw: string): number {
  const trimmed = raw.trim();
  if (!trimmed) return 200;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) return 200;
  return Math.min(MAX_DELETE_COUNT_UPPER, Math.max(0, Math.floor(parsed)));
}

function parseMaxDeleteRatio(raw: string): number {
  const trimmed = raw.trim();
  if (!trimmed) return 0.15;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) return 0.15;
  return Math.min(1, Math.max(0, parsed));
}

export function TaskCleanTab({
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
      <FormRow label="关联元数据回收" tip="删除 STRM 时自动清理配对孤儿元数据">
        <div className="pt-1">
          <Switch
            checked={editing.enable_paired_orphan_gc}
            onChange={(v) => onChange({ ...editing, enable_paired_orphan_gc: v })}
          />
        </div>
      </FormRow>
      <FormRow label="整目录合并删除" tip="整目录删除时合并清理并只刷新一次父目录">
        <div className="pt-1">
          <Switch
            checked={editing.direct_folder_delete_fastpath}
            onChange={(v) => onChange({ ...editing, direct_folder_delete_fastpath: v })}
          />
        </div>
      </FormRow>
      <FormRow label="保留外挂字幕" tip="删除视频时保留常见外挂字幕文件">
        <div className="pt-1">
          <Switch
            checked={editing.protect_subtitles_on_delete}
            onChange={(v) => onChange({ ...editing, protect_subtitles_on_delete: v })}
          />
        </div>
      </FormRow>
      <FormRow label="清理空目录">
        <div className="pt-1">
          <Switch
            checked={editing.clean_empty_folders}
            onChange={(v) => onChange({ ...editing, clean_empty_folders: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="删除阈值拦截"
        tip="开启：单次删除超阈值时挂起至待办审批；关闭：默认直接全放行删除"
      >
        <div className="pt-1">
          <Switch
            checked={editing.circuit_breaker_enabled}
            onChange={(v) => onChange({ ...editing, circuit_breaker_enabled: v })}
          />
        </div>
      </FormRow>
      {editing.circuit_breaker_enabled && (
        <>
          <FormRow label="单次删除数量上限" error={fieldErrors.max_delete_count}>
            <FieldInput
              type="number"
              min={0}
              max={MAX_DELETE_COUNT_UPPER}
              step={1}
              value={editing.max_delete_count}
              onChange={(e) =>
                onChange({
                  ...editing,
                  max_delete_count: parseMaxDeleteCount(e.target.value),
                })
              }
              className={`${inputCls} font-mono text-xs w-44`}
            />
          </FormRow>
          <FormRow
            label="单次删除比例上限"
            tip="0.0 ~ 1.0，如 0.15 表示 15%"
            error={fieldErrors.max_delete_ratio}
          >
            <FieldInput
              type="number"
              step="any"
              min={0}
              max={1}
              value={editing.max_delete_ratio}
              onChange={(e) =>
                onChange({
                  ...editing,
                  max_delete_ratio: parseMaxDeleteRatio(e.target.value),
                })
              }
              className={`${inputCls} font-mono text-xs w-44`}
            />
          </FormRow>
        </>
      )}
    </div>
  );
}
