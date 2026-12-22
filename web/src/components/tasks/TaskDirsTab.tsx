import { FolderPlus, Plus, Trash2, X } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../types/tasks';
import { FieldInput, FieldSelect, FormRow } from '../ui/FormControls';
import { ScrollableTable } from '../ui/ScrollableTable';
import {
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  tableThCls,
} from '../ui/styles';
import { getEffectiveMappings } from './taskFormHelpers';
import { type TaskFieldErrors, getMissingMountCheckError } from './useTaskEditor';

export function TaskDirsTab({
  editing,
  drives,
  config,
  fieldErrors = {},
  onChange,
  onSetMappings,
  onOpenDirPicker,
}: {
  editing: SyncTask;
  drives: DriveRecord[];
  config: AppConfig;
  fieldErrors?: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
}) {
  const mappings = getEffectiveMappings(editing);
  const rawMountCheckId = editing.mount_check_group_id || '';
  const trimmedMountCheckId = rawMountCheckId.trim();
  const missingMountCheckError = getMissingMountCheckError(rawMountCheckId, config.mount_checks);
  const hasMissingMountCheck = Boolean(missingMountCheckError);
  const mountCheckError = fieldErrors.mount_check_group_id ?? missingMountCheckError;

  const handleLocalMountRootChange = (nextRoot: string) => {
    const prevRoot = editing.local_mount_root.trim();
    const existingMappings = editing.folder_mappings ?? [];
    const hasMatchingOverride =
      prevRoot.length > 0 && existingMappings.some((m) => m.local_mount_path.trim() === prevRoot);
    if (!hasMatchingOverride) {
      onChange({ ...editing, local_mount_root: nextRoot });
      return;
    }
    const nextMappings = existingMappings.map((m) =>
      m.local_mount_path.trim() === prevRoot ? { ...m, local_mount_path: '' } : m
    );
    onChange({
      ...editing,
      local_mount_root: nextRoot,
      folder_mappings: nextMappings,
    });
  };

  return (
    <div className="space-y-1">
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
          onChange={(e) =>
            onChange({
              ...editing,
              drive_id: e.target.value,
              folder_mappings: [],
              cloud_monitor_path: '/',
              cloud_monitor_folder_id: '',
            })
          }
          className={selectCls}
        >
          <option value="">纯本地目录扫描 (不绑定网盘)</option>
          {drives.map((d) => (
            <option key={d.drive_id} value={d.drive_id}>
              {d.drive_name} ({d.total_nodes.toLocaleString()} 节点)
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
      <FormRow label="本地挂载根目录" tip="本地路径模式或本地扫描时填写挂载根路径">
        <FieldInput
          value={editing.local_mount_root}
          onChange={(e) => handleLocalMountRootChange(e.target.value)}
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

      <FormRow
        label="监控目录列表"
        required
        error={fieldErrors.folder_mappings}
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
                {mappings.map((m, idx) => (
                  <tr key={idx}>
                    <td className="p-2">
                      <input
                        aria-label={`第 ${idx + 1} 条网盘源目录路径`}
                        aria-invalid={idx === 0 && fieldErrors.folder_mappings ? true : undefined}
                        value={m.cloud_path}
                        onChange={(e) => {
                          const list = [...mappings];
                          list[idx] = {
                            ...list[idx],
                            cloud_path: e.target.value,
                            cloud_folder_id: '',
                          };
                          onSetMappings(list);
                        }}
                        placeholder="/动漫/2026新番 (填 / 代表整盘)"
                        className={`${inputCls} font-mono text-xs`}
                      />
                    </td>
                    <td className="p-2">
                      <input
                        aria-label={`第 ${idx + 1} 条输出子目录`}
                        value={m.strm_sub_dir}
                        onChange={(e) => {
                          const list = [...mappings];
                          list[idx] = { ...list[idx], strm_sub_dir: e.target.value };
                          onSetMappings(list);
                        }}
                        placeholder="留空直出根目录，或填子目录名如 2026新番"
                        className={`${inputCls} font-mono text-xs`}
                      />
                    </td>
                    <td className="p-2">
                      <div className="relative flex items-center">
                        <input
                          aria-label={`第 ${idx + 1} 条独立挂载路径`}
                          value={m.local_mount_path}
                          onChange={(e) => {
                            const list = [...mappings];
                            list[idx] = { ...list[idx], local_mount_path: e.target.value };
                            onSetMappings(list);
                          }}
                          placeholder="留空继承根目录"
                          className={`${inputCls} font-mono text-xs ${m.local_mount_path ? 'pr-11 lg:pr-7' : ''}`}
                        />
                        {m.local_mount_path && (
                          <button
                            type="button"
                            onClick={() => {
                              const list = [...mappings];
                              list[idx] = { ...list[idx], local_mount_path: '' };
                              onSetMappings(list);
                            }}
                            aria-label={`清空第 ${idx + 1} 条独立挂载路径`}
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
                        disabled={mappings.length <= 1}
                        onClick={() => {
                          const list = mappings.filter((_, i) => i !== idx);
                          onSetMappings(list);
                        }}
                        aria-label={`删除第 ${idx + 1} 条目录映射`}
                        title="删除目录映射"
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </ScrollableTable>
          </div>

          <div className="flex flex-wrap gap-2">
            {editing.drive_id && (
              <button
                type="button"
                onClick={() => onOpenDirPicker(editing.drive_id)}
                className={btnPrimaryCls}
              >
                <FolderPlus className="h-3.5 w-3.5" /> 从网盘目录树勾选文件夹
              </button>
            )}
            <button
              type="button"
              onClick={() =>
                onSetMappings([
                  ...mappings,
                  {
                    cloud_path: '',
                    cloud_folder_id: '',
                    strm_sub_dir: '',
                    local_mount_path: '',
                  },
                ])
              }
              className={btnSecondaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 手动添加行
            </button>
          </div>
        </div>
      </FormRow>
    </div>
  );
}
