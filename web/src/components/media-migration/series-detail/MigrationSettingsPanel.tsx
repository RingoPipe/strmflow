import { useId } from 'react';
import type {
  MediaMigrationGranularity,
  MergeableVersionCluster,
  SeasonCatalogDetail,
  SharedMetaSyncMode,
  VersionProgressRow,
} from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';
import { cn } from '../cn';

export interface MigrationSettingsPanelProps {
  isMovie: boolean;
  currentSeason: SeasonCatalogDetail | null;
  granularity: MediaMigrationGranularity;
  onGranularityChange: (granularity: MediaMigrationGranularity) => void;
  canMigrateSeason: boolean;
  canMigrateVersion: boolean;
  availableVersions: VersionProgressRow[];
  selectedVersionKey: string;
  onSelectedVersionKeyChange: (versionKey: string) => void;
  activeCluster: MergeableVersionCluster | null;
  includeClusterMembers: boolean;
  onIncludeClusterMembersChange: (include: boolean) => void;
  postMergeChoice: string;
  onPostMergeChoiceChange: (choice: string) => void;
  postMergeCustomGroup: string;
  onPostMergeCustomGroupChange: (group: string) => void;
  customPostMergeError?: string | null;
  targetTasks: SyncTask[];
  dstTaskId: string;
  onDstTaskIdChange: (taskId: string) => void;
  dstSubpath: string;
  onDstSubpathChange: (subpath: string) => void;
  dstSubpathError?: string | null;
  conflictPolicy: string;
  onConflictPolicyChange: (policy: string) => void;
  sharedMetaMode: SharedMetaSyncMode;
  onSharedMetaModeChange: (mode: SharedMetaSyncMode) => void;
  refreshEmby: boolean;
  onRefreshEmbyChange: (refresh: boolean) => void;
  refreshRclone: boolean;
  onRefreshRcloneChange: (refresh: boolean) => void;
}

export function MigrationSettingsPanel({
  isMovie,
  currentSeason,
  granularity,
  onGranularityChange,
  canMigrateSeason,
  canMigrateVersion,
  availableVersions,
  selectedVersionKey,
  onSelectedVersionKeyChange,
  activeCluster,
  includeClusterMembers,
  onIncludeClusterMembersChange,
  postMergeChoice,
  onPostMergeChoiceChange,
  postMergeCustomGroup,
  onPostMergeCustomGroupChange,
  customPostMergeError = null,
  targetTasks,
  dstTaskId,
  onDstTaskIdChange,
  dstSubpath,
  onDstSubpathChange,
  dstSubpathError = null,
  conflictPolicy,
  onConflictPolicyChange,
  sharedMetaMode,
  onSharedMetaModeChange,
  refreshEmby,
  onRefreshEmbyChange,
  refreshRclone,
  onRefreshRcloneChange,
}: MigrationSettingsPanelProps) {
  const customGroupErrorId = useId();
  const subpathErrorId = useId();

  return (
    <div className="rounded-xl border border-border-default bg-surface-subtle/50 p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-ink-primary text-xs font-semibold">无损迁移目标与粒度设置</span>
        <div
          role="group"
          aria-label="迁移粒度"
          className="inline-flex rounded-lg border border-border-default bg-surface-card p-0.5 text-xs"
        >
          <button
            type="button"
            aria-pressed={granularity === 'series'}
            onClick={() => onGranularityChange('series')}
            className={cn(
              'rounded-md px-2.5 py-1 font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
              granularity === 'series'
                ? 'bg-surface-accent text-ink-accent'
                : 'text-ink-secondary hover:text-ink-primary'
            )}
          >
            {isMovie ? '迁移整部电影' : '迁移整部剧集'}
          </button>
          {!isMovie && (
            <button
              type="button"
              aria-pressed={granularity === 'season'}
              disabled={!canMigrateSeason}
              onClick={() => onGranularityChange('season')}
              className={cn(
                'rounded-md px-2.5 py-1 font-medium transition-colors disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                granularity === 'season'
                  ? 'bg-surface-accent text-ink-accent'
                  : 'text-ink-secondary hover:text-ink-primary'
              )}
            >
              仅迁移 {currentSeason?.season_name ?? '当前季'}
            </button>
          )}
          <button
            type="button"
            aria-pressed={granularity === 'version'}
            disabled={!canMigrateVersion}
            onClick={() => onGranularityChange('version')}
            className={cn(
              'rounded-md px-2.5 py-1 font-medium transition-colors disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
              granularity === 'version'
                ? 'bg-surface-accent text-ink-accent'
                : 'text-ink-secondary hover:text-ink-primary'
            )}
          >
            仅迁移单一版本
          </button>
        </div>
      </div>

      {granularity === 'version' && availableVersions.length > 0 && (
        <div className="space-y-2.5 rounded-xl border border-border-subtle bg-surface-card/80 p-3">
          <label className="block space-y-1 text-xs">
            <span className="text-ink-muted">选择要迁移的版本</span>
            <select
              aria-label="选择迁移版本"
              value={selectedVersionKey}
              onChange={(e) => onSelectedVersionKeyChange(e.target.value)}
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
            >
              {availableVersions.map((v) => (
                <option key={v.version_key} value={v.version_key}>
                  {isMovie
                    ? `${v.version_key}（${v.cells[0]?.file_name ?? `${v.present_count} 文件`}）`
                    : `${v.version_key}（${v.present_count}/${v.expected_count} 集）`}
                </option>
              ))}
            </select>
          </label>

          {activeCluster && (
            <div className="space-y-2 rounded-lg border border-border-warning bg-surface-warning/75 p-2.5 text-xs">
              <label className="inline-flex items-center gap-1.5 cursor-pointer font-medium text-ink-primary">
                <input
                  type="checkbox"
                  checked={includeClusterMembers}
                  onChange={(e) => onIncludeClusterMembersChange(e.target.checked)}
                />
                一并迁移同源互补版本（{activeCluster.member_release_groups.join(' / ')}，合计{' '}
                {activeCluster.combined_episode_count} 集）
              </label>
              {includeClusterMembers && (
                <div className="space-y-1.5 pt-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-ink-muted">迁移后命名合并：</span>
                    <select
                      aria-label="迁移后命名合并方式"
                      value={postMergeChoice}
                      onChange={(e) => onPostMergeChoiceChange(e.target.value)}
                      className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                    >
                      <option value="none">不修改文件名（保持原样）</option>
                      {activeCluster.member_release_groups.map((g) => (
                        <option key={g} value={g}>
                          合并命名为：{g}
                        </option>
                      ))}
                      <option value="__custom__">自定义新制作组名...</option>
                    </select>
                    {postMergeChoice === '__custom__' && (
                      <input
                        type="text"
                        aria-label="迁移后自定义制作组名"
                        aria-invalid={Boolean(customPostMergeError) || undefined}
                        aria-describedby={customPostMergeError ? customGroupErrorId : undefined}
                        value={postMergeCustomGroup}
                        onChange={(e) => onPostMergeCustomGroupChange(e.target.value)}
                        placeholder="输入目标制作组名"
                        className="w-44 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                      />
                    )}
                  </div>
                  {customPostMergeError && (
                    <div
                      id={customGroupErrorId}
                      role="alert"
                      className="text-[11px] font-medium text-ink-danger"
                    >
                      {customPostMergeError}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
        <label className="space-y-1 text-xs">
          <span className="text-ink-muted">目标同步任务</span>
          <select
            aria-label="目标同步任务"
            value={dstTaskId}
            onChange={(e) => onDstTaskIdChange(e.target.value)}
            className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
          >
            <option value="">请选择目标任务...</option>
            {targetTasks.map((t) => (
              <option key={t.id} value={t.id}>
                {t.name}
              </option>
            ))}
          </select>
        </label>

        <label className="space-y-1 text-xs">
          <span className="text-ink-muted">目标子目录（可选）</span>
          <input
            type="text"
            aria-invalid={Boolean(dstSubpathError) || undefined}
            aria-describedby={dstSubpathError ? subpathErrorId : undefined}
            value={dstSubpath}
            onChange={(e) => onDstSubpathChange(e.target.value)}
            placeholder="如：2026年1月新番"
            className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
          />
          {dstSubpathError && (
            <span id={subpathErrorId} role="alert" className="block text-[11px] text-ink-danger">
              {dstSubpathError}
            </span>
          )}
        </label>

        <label className="space-y-1 text-xs">
          <span className="text-ink-muted">同名元数据冲突策略</span>
          <select
            aria-label="同名元数据冲突策略"
            value={conflictPolicy}
            onChange={(e) => onConflictPolicyChange(e.target.value)}
            className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
          >
            <option value="skip_existing">保留目标已有（推荐）</option>
            <option value="keep_newer">保留修改时间较新</option>
            <option value="overwrite">覆盖目标元数据</option>
          </select>
        </label>
      </div>

      {granularity !== 'series' && (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-end rounded-xl border border-border-subtle bg-surface-card/60 p-3">
          <label className="space-y-1 text-xs">
            <span className="text-ink-muted">共享整体元数据（tvshow.nfo / season.nfo / 海报）</span>
            <select
              aria-label="共享整体元数据策略"
              value={sharedMetaMode}
              onChange={(e) => onSharedMetaModeChange(e.target.value === 'skip' ? 'skip' : 'copy')}
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
            >
              <option value="copy">复制到目标，源与目标均保留（推荐）</option>
              <option value="skip">不同步整体元数据（由目标 Emby 自行刮削）</option>
            </select>
          </label>
          <p className="text-[11px] leading-relaxed text-ink-muted">
            单集配对字幕 / NFO /
            缩略图始终随视频一同移动；若目标端已存在整体元数据，将按上方「同名元数据冲突策略」决定覆盖或跳过。
          </p>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-4 pt-1 text-xs text-ink-secondary">
        <label className="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={refreshEmby}
            onChange={(e) => onRefreshEmbyChange(e.target.checked)}
          />
          迁移后自动刷新 Emby 源/目标媒体库
        </label>
        <label className="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={refreshRclone}
            onChange={(e) => onRefreshRcloneChange(e.target.checked)}
          />
          同时触发 Rclone / Alist 目录缓存刷新
        </label>
      </div>
    </div>
  );
}
