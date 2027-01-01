import { AlertTriangle, FolderPlus, Plus } from 'lucide-react';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';
import { FormRow } from '../../ui/FormControls';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { btnPrimaryCls, btnSecondaryCls, tableThCls } from '../../ui/styles';
import { TaskFolderMappingRow } from './TaskFolderMappingRow';
import {
  createEmptyFolderMapping,
  removeFolderMappingAt,
  resolveMappingStrmPreview,
  updateFolderMappingAt,
} from './taskDirsHelpers';

export interface TaskFolderMappingsSectionProps {
  editing?: SyncTask;
  driveName?: string;
  driveId: string;
  mappings: TaskFolderMapping[];
  error?: string;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
}

export function TaskFolderMappingsSection({
  editing,
  driveName = '',
  driveId,
  mappings,
  error,
  onSetMappings,
  onOpenDirPicker,
}: TaskFolderMappingsSectionProps) {
  const showLocalPreview =
    editing?.strm_mode === 'local' &&
    mappings.some(
      (m) =>
        Boolean((m.cloud_path ?? '').trim()) ||
        Boolean((m.local_mount_path ?? '').trim()) ||
        Boolean((editing.local_mount_root ?? '').trim())
    );
  const previews = showLocalPreview
    ? mappings.map((m) => resolveMappingStrmPreview(editing, driveName, m))
    : [];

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
        <div className="rounded-md border border-border-default">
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

        {showLocalPreview && (
          <div className="rounded-md border border-border-default bg-surface-subtle/60 px-3 py-2 text-xs space-y-1.5">
            <div className="font-medium text-ink-secondary">本地 .strm 内容预览</div>
            {previews.map((preview, idx) => (
              <div key={idx} className="space-y-1">
                <div className="font-mono text-[11px] text-ink-primary break-all">
                  <span className="text-ink-muted mr-1.5">#{idx + 1}</span>
                  {preview.previewContent || '（尚未配置挂载路径）'}
                </div>
                {preview.hasDuplicateTrailingSegment && (
                  <div className="flex flex-wrap items-center gap-2 rounded bg-amber-500/10 border border-amber-500/30 px-2 py-1 text-[11px] text-amber-700 dark:text-amber-300">
                    <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                    <span>
                      检测到疑似重复拼接目录段（自动拼上了云端相对路径）。若挂载盘直达该库目录，建议改用独立挂载路径。
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        onSetMappings(
                          updateFolderMappingAt(mappings, idx, {
                            local_mount_path: preview.suggestedMountPath,
                          })
                        )
                      }
                      className="rounded border border-amber-500/40 bg-amber-500/15 px-2 py-0.5 font-mono text-[11px] font-medium hover:bg-amber-500/25"
                    >
                      独立挂载路径设为 {preview.suggestedMountPath}
                    </button>
                  </div>
                )}
              </div>
            ))}
          </div>
        )}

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
