import { FolderPlus, Plus } from 'lucide-react';
import type { TaskFolderMapping } from '../../../types/tasks';
import { FormRow } from '../../ui/FormControls';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { btnPrimaryCls, btnSecondaryCls, tableThCls } from '../../ui/styles';
import { TaskFolderMappingRow } from './TaskFolderMappingRow';
import {
  createEmptyFolderMapping,
  removeFolderMappingAt,
  updateFolderMappingAt,
} from './taskDirsHelpers';

export interface TaskFolderMappingsSectionProps {
  driveId: string;
  mappings: TaskFolderMapping[];
  error?: string;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
}

export function TaskFolderMappingsSection({
  driveId,
  mappings,
  error,
  onSetMappings,
  onOpenDirPicker,
}: TaskFolderMappingsSectionProps) {
  return (
    <FormRow
      label="监控目录列表"
      required
      error={error}
      fullWidth
      tip="勾选需同步的云端目录，子目录留空输出至根目录"
      group
    >
      <div className="space-y-2.5">
        <div className="rounded-md border border-border-default overflow-hidden">
          <ScrollableTable label="监控目录映射列表">
            <thead>
              <tr>
                <th scope="col" className={tableThCls}>
                  网盘源目录路径
                </th>
                <th scope="col" className={tableThCls}>
                  输出子目录 (相对或绝对路径)
                </th>
                <th scope="col" className={tableThCls}>
                  独立挂载路径 (可选)
                </th>
                <th scope="col" className={`${tableThCls} w-14 text-right`}>
                  删除
                </th>
              </tr>
            </thead>
            <tbody className="sf-tbody">
              {mappings.map((mapping, idx) => (
                <TaskFolderMappingRow
                  key={idx}
                  mapping={mapping}
                  index={idx}
                  canDelete={mappings.length > 1}
                  isFirstRowInvalid={idx === 0 && Boolean(error)}
                  onPatch={(patch) => onSetMappings(updateFolderMappingAt(mappings, idx, patch))}
                  onRemove={() => onSetMappings(removeFolderMappingAt(mappings, idx))}
                />
              ))}
            </tbody>
          </ScrollableTable>
        </div>

        <div className="flex flex-wrap gap-2">
          {driveId && (
            <button
              type="button"
              onClick={() => onOpenDirPicker(driveId)}
              className={btnPrimaryCls}
            >
              <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" /> 从网盘目录树勾选文件夹
            </button>
          )}
          <button
            type="button"
            onClick={() => onSetMappings([...mappings, createEmptyFolderMapping()])}
            className={btnSecondaryCls}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 手动添加行
          </button>
        </div>
      </div>
    </FormRow>
  );
}
