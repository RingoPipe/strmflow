import { ArrowRight, Loader2 } from 'lucide-react';
import type {
  FmStorageMedium,
  LocalMoveConflictPolicy,
  NonTaskStrmMode,
} from '../../../../types/filemanager';
import { FieldInput, FieldSelect, Switch } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import type { MoveMigrationState } from './useMoveMigrationInspect';

interface MoveMigrationOptionsCardProps {
  state: MoveMigrationState;
  localMedia: FmStorageMedium[];
}

function isLocalMoveConflictPolicy(value: string): value is LocalMoveConflictPolicy {
  return value === 'skip_existing' || value === 'keep_newer' || value === 'overwrite';
}

function isNonTaskStrmMode(value: string): value is NonTaskStrmMode {
  return value === 'meta_only' || value === 'rewrite_prefix' || value === 'regenerate_by_task';
}

export function MoveMigrationOptionsCard({ state, localMedia }: MoveMigrationOptionsCardProps) {
  if (!state.eligible) return null;

  const { inspect, inspecting, enabled } = state;
  const hasSrcTask = Boolean(inspect?.src_task);
  const hasDstTask = Boolean(inspect?.dst_task);
  const needsCustomLocal = !hasSrcTask || !hasDstTask;

  return (
    <div
      data-testid="move-migration-card"
      className="rounded-xl border border-line bg-surface-subtle/60 p-3 space-y-2.5"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <div className="flex items-center gap-2 text-xs font-medium text-ink">
            <span>联动迁移本地元数据与 STRM</span>
            {inspecting && (
              <Loader2 className="h-3 w-3 animate-spin text-ink-muted" aria-hidden="true" />
            )}
            {inspect && (
              <span className="rounded bg-surface-muted px-1.5 py-0.5 text-[11px] font-normal text-ink-secondary">
                {inspect.same_drive ? '同盘移动' : '跨盘移动'}
              </span>
            )}
          </div>
          {inspect && (
            <div className="text-[11px] text-ink-muted leading-relaxed">
              {hasSrcTask && hasDstTask ? (
                <span className="inline-flex flex-wrap items-center gap-1">
                  <span className="font-medium text-ink-secondary">
                    {inspect.src_task?.task_name}
                  </span>
                  <ArrowRight className="h-3 w-3 shrink-0" aria-hidden="true" />
                  <span className="font-medium text-ink-secondary">
                    {inspect.dst_task?.task_name}
                  </span>
                  <span>
                    · 本地元数据 {inspect.local_meta_count} 个 · STRM {inspect.local_strm_count} 个
                    {inspect.target_conflict_count > 0
                      ? ` · 目标同名 ${inspect.target_conflict_count} 个`
                      : ''}
                  </span>
                </span>
              ) : (
                <span>{inspect.reason}</span>
              )}
            </div>
          )}
        </div>
        <div className="shrink-0 pt-0.5">
          <Switch
            ariaLabel="联动迁移本地元数据与 STRM"
            checked={enabled}
            onChange={state.setEnabled}
          />
        </div>
      </div>

      {enabled && (
        <div className="border-t border-line/70 pt-2.5 space-y-2.5">
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <label className="space-y-1 text-[11px] text-ink-secondary">
              <span>同名元数据冲突策略</span>
              <FieldSelect
                aria-label="同名元数据冲突策略"
                value={state.conflictPolicy}
                onChange={(e) => {
                  if (isLocalMoveConflictPolicy(e.target.value)) {
                    state.setConflictPolicy(e.target.value);
                  }
                }}
                className={`${selectCls} text-xs`}
              >
                <option value="skip_existing">保留目标已有（跳过）</option>
                <option value="keep_newer">保留较新文件</option>
                <option value="overwrite">覆盖目标文件</option>
              </FieldSelect>
            </label>

            {!hasDstTask ? (
              <label className="space-y-1 text-[11px] text-ink-secondary">
                <span>非任务目录 STRM 处理</span>
                <FieldSelect
                  aria-label="非任务目录 STRM 处理"
                  value={state.strmMode}
                  onChange={(e) => {
                    if (isNonTaskStrmMode(e.target.value)) {
                      state.setStrmMode(e.target.value);
                    }
                  }}
                  className={`${selectCls} text-xs`}
                >
                  <option value="meta_only">仅搬移本地元数据</option>
                  <option value="rewrite_prefix">搬移并按前缀改写 .strm</option>
                </FieldSelect>
              </label>
            ) : (
              <div className="flex flex-col justify-end pb-1.5 text-[11px] text-ink-muted">
                STRM 将自动按目标任务规则重建
              </div>
            )}
          </div>

          {needsCustomLocal && (
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {!hasSrcTask && (
                <label className="space-y-1 text-[11px] text-ink-secondary">
                  <span>自定义本地源父目录</span>
                  <FieldInput
                    aria-label="自定义本地源父目录"
                    value={state.customSrcLocalDir}
                    onChange={(e) => state.setCustomSrcLocalDir(e.target.value)}
                    placeholder={localMedia[0]?.root_path || '/Media/Anime'}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </label>
              )}
              {!hasDstTask && (
                <label className="space-y-1 text-[11px] text-ink-secondary">
                  <span>自定义本地目标目录</span>
                  <FieldInput
                    aria-label="自定义本地目标目录"
                    value={state.customDstLocalDir}
                    onChange={(e) => state.setCustomDstLocalDir(e.target.value)}
                    placeholder={localMedia[0]?.root_path || '/Media/Archive'}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </label>
              )}
            </div>
          )}

          {!hasDstTask && state.strmMode === 'rewrite_prefix' && (
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label className="space-y-1 text-[11px] text-ink-secondary">
                <span>STRM 原路径前缀</span>
                <FieldInput
                  aria-label="STRM 原路径前缀"
                  value={state.rewriteFromPrefix}
                  onChange={(e) => state.setRewriteFromPrefix(e.target.value)}
                  placeholder="/追新动漫"
                  className={`${inputCls} font-mono text-xs`}
                />
              </label>
              <label className="space-y-1 text-[11px] text-ink-secondary">
                <span>STRM 新路径前缀</span>
                <FieldInput
                  aria-label="STRM 新路径前缀"
                  value={state.rewriteToPrefix}
                  onChange={(e) => state.setRewriteToPrefix(e.target.value)}
                  placeholder="/完结动漫"
                  className={`${inputCls} font-mono text-xs`}
                />
              </label>
            </div>
          )}

          <div className="flex flex-wrap items-center gap-4 pt-0.5 text-xs text-ink-secondary">
            <label className="inline-flex items-center gap-2">
              <Switch
                ariaLabel="联动刷新 Emby"
                checked={state.refreshEmby}
                onChange={state.setRefreshEmby}
              />
              <span>双路径刷新 Emby</span>
            </label>
            <label className="inline-flex items-center gap-2">
              <Switch
                ariaLabel="联动刷新 Rclone"
                checked={state.refreshRclone}
                onChange={state.setRefreshRclone}
              />
              <span>刷新 Rclone / Alist</span>
            </label>
          </div>
        </div>
      )}
    </div>
  );
}
