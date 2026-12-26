import { Trash2, X } from 'lucide-react';
import type { TaskFolderMapping } from '../../../types/tasks';
import { btnDangerCls, inputCls } from '../../ui/styles';

export interface TaskFolderMappingRowProps {
  mapping: TaskFolderMapping;
  index: number;
  canDelete: boolean;
  isFirstRowInvalid: boolean;
  onPatch: (patch: Partial<TaskFolderMapping>) => void;
  onRemove: () => void;
}

export function TaskFolderMappingRow({
  mapping,
  index,
  canDelete,
  isFirstRowInvalid,
  onPatch,
  onRemove,
}: TaskFolderMappingRowProps) {
  const rowNumber = index + 1;

  return (
    <tr>
      <td className="p-2">
        <input
          aria-label={`第 ${rowNumber} 条网盘源目录路径`}
          aria-invalid={isFirstRowInvalid ? true : undefined}
          value={mapping.cloud_path}
          onChange={(e) =>
            onPatch({
              cloud_path: e.target.value,
              cloud_folder_id: '',
            })
          }
          placeholder="/动漫/2026新番 (填 / 代表整盘)"
          className={`${inputCls} font-mono text-xs`}
        />
      </td>
      <td className="p-2">
        <input
          aria-label={`第 ${rowNumber} 条输出子目录`}
          value={mapping.strm_sub_dir}
          onChange={(e) => onPatch({ strm_sub_dir: e.target.value })}
          placeholder="留空直出根目录，或填子目录名如 2026新番"
          className={`${inputCls} font-mono text-xs`}
        />
      </td>
      <td className="p-2">
        <div className="relative flex items-center">
          <input
            aria-label={`第 ${rowNumber} 条独立挂载路径`}
            value={mapping.local_mount_path}
            onChange={(e) => onPatch({ local_mount_path: e.target.value })}
            placeholder="留空继承根目录"
            className={`${inputCls} font-mono text-xs ${mapping.local_mount_path ? 'pr-11 lg:pr-7' : ''}`}
          />
          {mapping.local_mount_path && (
            <button
              type="button"
              onClick={() => onPatch({ local_mount_path: '' })}
              aria-label={`清空第 ${rowNumber} 条独立挂载路径`}
              title="清空独立挂载路径"
              className="absolute right-0 lg:right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-0.5 text-ink-muted hover:text-ink-primary"
            >
              <X className="h-3.5 w-3.5 lg:h-3 lg:w-3" aria-hidden="true" />
            </button>
          )}
        </div>
      </td>
      <td className="p-2 text-right">
        <button
          type="button"
          disabled={!canDelete}
          onClick={onRemove}
          aria-label={`删除第 ${rowNumber} 条目录映射`}
          title="删除目录映射"
          className={btnDangerCls}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </td>
    </tr>
  );
}
