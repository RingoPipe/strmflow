import { useId } from 'react';
import { Loader2 } from 'lucide-react';
import { Modal } from '../../ui/Modal';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';
import {
  clampQuietDays,
  MAX_QUIET_DAYS,
  MIN_QUIET_DAYS,
  parseCompletionScope,
  parseConnectorClusterPolicy,
  parseExecutionMode,
  parseGranularity,
  parseSharedMetaMode,
  parseVersionPolicy,
  validateCronExpr,
  validateRuleDraft,
  validateSubpath,
} from './ruleHelpers';

interface RuleEditorModalProps {
  open: boolean;
  draft: MediaMigrationRule;
  groupsText: string;
  saving: boolean;
  tasks: SyncTask[];
  onDraftChange: (next: MediaMigrationRule) => void;
  onGroupsTextChange: (next: string) => void;
  onClose: () => void;
  onSave: () => void;
}

export function RuleEditorModal({
  open,
  draft,
  groupsText,
  saving,
  tasks,
  onDraftChange,
  onGroupsTextChange,
  onClose,
  onSave,
}: RuleEditorModalProps) {
  const formId = useId();
  const taskErrorId = useId();
  const cronErrorId = useId();
  const subpathErrorId = useId();
  const validation = validateRuleDraft(draft);
  const cronError = validateCronExpr(draft.cron_expr);
  const subpathError = validateSubpath(draft.dst_subpath);
  const canSave = !saving && validation.valid;

  return (
    <Modal
      open={open}
      title={draft.id ? '编辑自动归档规则' : '新建自动归档规则'}
      widthCls="max-w-xl"
      busy={saving}
      onClose={onClose}
      footer={
        <>
          <button
            type="button"
            disabled={saving}
            onClick={onClose}
            className="rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs text-ink-secondary disabled:opacity-50"
          >
            取消
          </button>
          <button
            type="submit"
            form={formId}
            disabled={!canSave}
            aria-busy={saving || undefined}
            className="sf-btn-primary inline-flex items-center gap-1.5 rounded-lg border px-4 py-1.5 text-xs font-semibold disabled:opacity-50"
          >
            {saving && <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />}
            保存规则
          </button>
        </>
      }
    >
      <form
        id={formId}
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          if (canSave) {
            onSave();
          }
        }}
        className="space-y-3.5 text-xs"
      >
        <label className="block space-y-1">
          <span className="text-ink-muted">规则名称</span>
          <input
            type="text"
            required
            aria-invalid={!draft.name.trim() || undefined}
            value={draft.name}
            onChange={(e) => onDraftChange({ ...draft, name: e.target.value })}
            placeholder="例如：追新番单季完结自动归档"
            className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
          />
        </label>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="block space-y-1">
            <span className="text-ink-muted">源同步任务</span>
            <select
              aria-invalid={validation.sameTaskError || undefined}
              aria-describedby={validation.sameTaskError ? taskErrorId : undefined}
              value={draft.src_task_id}
              onChange={(e) => onDraftChange({ ...draft, src_task_id: e.target.value })}
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              {tasks.length === 0 ? (
                <option value="">暂无可用同步任务</option>
              ) : (
                tasks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))
              )}
            </select>
          </label>
          <label className="block space-y-1">
            <span className="text-ink-muted">目标同步任务</span>
            <select
              aria-invalid={validation.sameTaskError || undefined}
              aria-describedby={validation.sameTaskError ? taskErrorId : undefined}
              value={draft.dst_task_id}
              onChange={(e) => onDraftChange({ ...draft, dst_task_id: e.target.value })}
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              {tasks.length === 0 ? (
                <option value="">暂无可用同步任务</option>
              ) : (
                tasks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))
              )}
            </select>
          </label>
        </div>

        {validation.sameTaskError && (
          <div
            id={taskErrorId}
            role="alert"
            className="rounded-lg border border-border-danger bg-surface-danger px-2.5 py-1.5 text-xs text-ink-danger"
          >
            源同步任务与目标同步任务不能相同
          </div>
        )}

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="block space-y-1">
            <span className="text-ink-muted">迁移粒度</span>
            <select
              value={draft.granularity}
              onChange={(e) =>
                onDraftChange({
                  ...draft,
                  granularity: parseGranularity(e.target.value),
                })
              }
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="season">按单季目录迁移（适合多季连载）</option>
              <option value="version">按单一版本迁移（仅迁齐集制作组，保留其他版本）</option>
              <option value="series">迁移整部剧集目录</option>
            </select>
          </label>
          <label className="block space-y-1">
            <span className="text-ink-muted">完结判定条件</span>
            <select
              value={draft.completion_scope}
              onChange={(e) =>
                onDraftChange({
                  ...draft,
                  completion_scope: parseCompletionScope(e.target.value),
                })
              }
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="season_ended">本季完结（官方末集已播）</option>
              <option value="series_ended">全剧完结（TMDB Ended/Canceled）</option>
            </select>
          </label>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="block space-y-1">
            <span className="text-ink-muted">多版本齐集策略</span>
            <select
              value={draft.version_policy}
              onChange={(e) =>
                onDraftChange({
                  ...draft,
                  version_policy: parseVersionPolicy(e.target.value),
                })
              }
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="all_versions">全部已有版本均齐集</option>
              <option value="preferred_groups">指定优先制作组齐集</option>
              <option value="any_version_quiet_days">任一版本齐集 + 连续静默 N 天</option>
            </select>
          </label>

          <label className="block space-y-1">
            <span className="text-ink-muted">执行方式</span>
            <select
              value={draft.execution_mode}
              onChange={(e) =>
                onDraftChange({
                  ...draft,
                  execution_mode: parseExecutionMode(e.target.value),
                })
              }
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="approval">生成待办审批（安全推荐）</option>
              <option value="auto">直接自动无损迁移</option>
            </select>
          </label>
        </div>

        <label className="block space-y-1">
          <span className="text-ink-muted">同源版本连接词冲突处理（&amp; / @ 分裂互补）</span>
          <select
            aria-label="同源版本连接词冲突处理"
            value={draft.connector_cluster_policy ?? 'fallback_approval'}
            onChange={(e) =>
              onDraftChange({
                ...draft,
                connector_cluster_policy: parseConnectorClusterPolicy(e.target.value),
              })
            }
            className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
          >
            <option value="fallback_approval">
              降级为人工审批（推荐：普通条目自动迁，冲突条目进审批自选目标组名）
            </option>
            <option value="auto_merge">自动规范合并后迁移（按推荐制作组统一命名）</option>
            <option value="migrate_as_is">不改名原样直接迁移（保留原文件名）</option>
            <option value="strict">严格模式（仅单版本齐集触发，连接词分裂跳过）</option>
          </select>
        </label>

        {draft.version_policy === 'preferred_groups' && (
          <label className="block space-y-1">
            <span className="text-ink-muted">优先制作组关键词（逗号分隔）</span>
            <input
              type="text"
              value={groupsText}
              onChange={(e) => onGroupsTextChange(e.target.value)}
              placeholder="例如：LoliHouse, VCB-Studio, ANi"
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
            />
          </label>
        )}

        {draft.version_policy === 'any_version_quiet_days' && (
          <label className="block space-y-1">
            <span className="text-ink-muted">静默等待天数（天）</span>
            <input
              type="number"
              min={MIN_QUIET_DAYS}
              max={MAX_QUIET_DAYS}
              value={draft.quiet_days}
              onChange={(e) =>
                onDraftChange({ ...draft, quiet_days: clampQuietDays(e.target.value) })
              }
              className="w-32 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary tabular-nums"
            />
          </label>
        )}

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="block space-y-1">
            <span className="text-ink-muted">共享整体元数据策略（单季/单版本）</span>
            <select
              aria-label="规则共享整体元数据策略"
              value={draft.shared_meta_mode ?? 'copy'}
              onChange={(e) =>
                onDraftChange({
                  ...draft,
                  shared_meta_mode: parseSharedMetaMode(e.target.value),
                })
              }
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="copy">复制到目标，源与目标均保留（推荐）</option>
              <option value="skip">不同步整体元数据（由 Emby 自行刮削）</option>
            </select>
          </label>
          <label className="block space-y-1">
            <span className="text-ink-muted">同名元数据冲突策略</span>
            <select
              aria-label="规则元数据冲突策略"
              value={draft.conflict_policy}
              onChange={(e) => onDraftChange({ ...draft, conflict_policy: e.target.value })}
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
            >
              <option value="skip_existing">保留目标已有（推荐）</option>
              <option value="keep_newer">保留修改时间较新</option>
              <option value="overwrite">覆盖目标元数据</option>
            </select>
          </label>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="block space-y-1">
            <span className="text-ink-muted">定时扫描 Cron（留空则仅手动/工作流触发）</span>
            <input
              type="text"
              aria-invalid={Boolean(cronError) || undefined}
              aria-describedby={cronError ? cronErrorId : undefined}
              value={draft.cron_expr}
              onChange={(e) => onDraftChange({ ...draft, cron_expr: e.target.value })}
              placeholder="0 4 * * *"
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 font-mono text-ink-primary"
            />
            {cronError && (
              <span id={cronErrorId} role="alert" className="block text-[11px] text-ink-danger">
                {cronError}
              </span>
            )}
          </label>
          <label className="block space-y-1">
            <span className="text-ink-muted">目标子目录（可选）</span>
            <input
              type="text"
              aria-invalid={Boolean(subpathError) || undefined}
              aria-describedby={subpathError ? subpathErrorId : undefined}
              value={draft.dst_subpath}
              onChange={(e) => onDraftChange({ ...draft, dst_subpath: e.target.value })}
              placeholder="留空则直接放入目标任务根目录"
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
            />
            {subpathError && (
              <span id={subpathErrorId} role="alert" className="block text-[11px] text-ink-danger">
                {subpathError}
              </span>
            )}
          </label>
        </div>
      </form>
    </Modal>
  );
}
