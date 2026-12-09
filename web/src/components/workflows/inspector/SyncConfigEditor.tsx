import type { DriveRecord, SyncTask, WorkflowNode } from '../../../types';
import { Switch, inputCls, selectCls } from '../../UiPrimitives';
import { resolveDedupeFlag, resolveTaskSyncMode } from './inspectorHelpers';

export interface SyncConfigEditorProps {
  selectedNode: WorkflowNode;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onUpdateConfig: (patch: Record<string, unknown>) => void;
}

export function SyncConfigEditor({
  selectedNode,
  drives,
  tasks,
  onUpdateConfig,
}: SyncConfigEditorProps) {
  switch (selectedNode.kind) {
    case 'drive_pull_tree':
    case 'drive_incremental':
    case 'drive_dedupe':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">目标网盘</label>
            <select
              value={selectedNode.config.drive_id || ''}
              onChange={(e) => onUpdateConfig({ drive_id: e.target.value })}
              className={selectCls}
            >
              <option value="">请选择网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </select>
          </div>
          {selectedNode.kind === 'drive_incremental' && (
            <Switch
              checked={Boolean(selectedNode.config.dry_run)}
              onChange={(v) => onUpdateConfig({ dry_run: v })}
              label="演练模式 (Dry-Run)"
            />
          )}
          {selectedNode.kind === 'drive_dedupe' && (
            <>
              <div>
                <label className="block text-[11px] font-medium text-ink-muted mb-1">
                  限定目录前缀（留空整盘）
                </label>
                <input
                  value={selectedNode.config.path_prefix || ''}
                  onChange={(e) => onUpdateConfig({ path_prefix: e.target.value })}
                  placeholder="例如 /_strmflow_e2e_test"
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div>
                <label className="block text-[11px] font-medium text-ink-muted mb-1">
                  同名不同大小策略
                </label>
                <select
                  value={selectedNode.config.size_mismatch_policy || 'keep_largest'}
                  onChange={(e) => onUpdateConfig({ size_mismatch_policy: e.target.value })}
                  className={selectCls}
                >
                  <option value="keep_largest">保留最大份（推荐）</option>
                  <option value="rename_keep_all">改名全部保留</option>
                  <option value="skip">跳过，暂不处理</option>
                </select>
              </div>
              <Switch
                checked={resolveDedupeFlag(selectedNode.config, 'dry_run')}
                onChange={(v) => onUpdateConfig({ dry_run: v })}
                label="仅预览 (Dry-Run)"
              />
              <Switch
                checked={resolveDedupeFlag(selectedNode.config, 'clean_zero_byte_files')}
                onChange={(v) => onUpdateConfig({ clean_zero_byte_files: v })}
                label="清理 0 字节空文件"
              />
              <Switch
                checked={resolveDedupeFlag(selectedNode.config, 'clean_empty_dirs')}
                onChange={(v) => onUpdateConfig({ clean_empty_dirs: v })}
                label="清理空目录"
              />
            </>
          )}
        </div>
      );

    case 'task_sync': {
      const mode = resolveTaskSyncMode(selectedNode.config);
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              目标同步任务
            </label>
            <select
              value={selectedNode.config.task_id || ''}
              onChange={(e) => onUpdateConfig({ task_id: e.target.value })}
              className={selectCls}
            >
              <option value="">请选择同步任务</option>
              {tasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">执行模式</label>
            <select
              value={mode}
              onChange={(e) => onUpdateConfig({ mode: e.target.value })}
              className={selectCls}
            >
              <option value="full_tree">树同步（按本地目录树快照对账）</option>
              <option value="incremental_api">增量同步（拉取云端最新变更）</option>
              <option value="full_local">扫本地（遍历本地挂载目录）</option>
            </select>
          </div>
          {mode === 'full_tree' && (
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                重名目录 / 文件冲突策略
              </label>
              <select
                value={selectedNode.config.duplicate_policy || 'skip'}
                onChange={(e) => onUpdateConfig({ duplicate_policy: e.target.value })}
                className={selectCls}
              >
                <option value="skip">跳过重名冲突（推荐，避免坏 STRM）</option>
                <option value="force_generate">忽视警告，强制生成</option>
              </select>
            </div>
          )}
          <Switch
            checked={Boolean(selectedNode.config.dry_run)}
            onChange={(v) => onUpdateConfig({ dry_run: v })}
            label="演练模式 (Dry-Run)"
          />
        </div>
      );
    }

    default:
      return null;
  }
}
