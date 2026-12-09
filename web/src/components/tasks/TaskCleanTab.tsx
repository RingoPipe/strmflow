import type { SyncTask } from '../../types';
import { FieldInput, FormRow, Switch, inputCls } from '../UiPrimitives';

export function TaskCleanTab({
  editing,
  onChange,
}: {
  editing: SyncTask;
  onChange: (next: SyncTask) => void;
}) {
  return (
    <div className="space-y-1">
      <FormRow
        label="关联元数据回收"
        tip="删除 STRM 时自动清理配对孤儿元数据"
      >
        <div className="pt-1">
          <Switch
            checked={editing.enable_paired_orphan_gc}
            onChange={(v) => onChange({ ...editing, enable_paired_orphan_gc: v })}
          />
        </div>
      </FormRow>
      <FormRow
        label="整目录合并删除"
        tip="整目录删除时合并清理并只刷新一次父目录"
      >
        <div className="pt-1">
          <Switch
            checked={editing.direct_folder_delete_fastpath}
            onChange={(v) =>
              onChange({ ...editing, direct_folder_delete_fastpath: v })
            }
          />
        </div>
      </FormRow>
      <FormRow label="保留外挂字幕" tip="删除视频时保留常见外挂字幕文件">
        <div className="pt-1">
          <Switch
            checked={editing.protect_subtitles_on_delete}
            onChange={(v) =>
              onChange({ ...editing, protect_subtitles_on_delete: v })
            }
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
        tip="单次删除超阈值时挂起，需人工确认"
      >
        <div className="pt-1">
          <Switch
            checked={editing.circuit_breaker_enabled}
            onChange={(v) =>
              onChange({ ...editing, circuit_breaker_enabled: v })
            }
          />
        </div>
      </FormRow>
      {editing.circuit_breaker_enabled && (
        <>
          <FormRow label="单次删除数量上限">
            <FieldInput
              type="number"
              min={1}
              value={editing.max_delete_count}
              onChange={(e) =>
                onChange({
                  ...editing,
                  max_delete_count: Number(e.target.value) || 200,
                })
              }
              className={`${inputCls} font-mono text-xs w-44`}
            />
          </FormRow>
          <FormRow label="单次删除比例上限" tip="0.01 ~ 1.0，如 0.15 表示 15%">
            <FieldInput
              type="number"
              step="0.01"
              min={0.01}
              max={1}
              value={editing.max_delete_ratio}
              onChange={(e) =>
                onChange({
                  ...editing,
                  max_delete_ratio: Number(e.target.value) || 0.15,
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
