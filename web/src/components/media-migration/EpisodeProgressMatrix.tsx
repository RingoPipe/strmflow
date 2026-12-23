import { useState } from 'react';
import { ArrowRightLeft, CheckCircle2, GitMerge, Layers, Loader2 } from 'lucide-react';
import type {
  MergeableVersionCluster,
  SeasonCatalogDetail,
  VersionEpisodeCell,
} from '../../types/mediaCatalog';
import { cn } from './cn';

function formatBytesShort(bytes: number): string {
  if (!bytes || bytes <= 0) return '';
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

function buildCellTooltip(cell: VersionEpisodeCell): string {
  const parts = [`第 ${cell.episode} 集`];
  if (cell.ep_title) parts.push(cell.ep_title);
  if (cell.air_date) parts.push(`播出: ${cell.air_date}`);
  if (cell.state === 'present') {
    const size = formatBytesShort(cell.file_size);
    parts.push(`已入库${cell.file_name ? ` · ${cell.file_name}` : ''}${size ? ` (${size})` : ''}`);
  } else if (cell.state === 'aired_missing') {
    parts.push('官方已播出 · 本版本未入库');
  } else {
    parts.push('官方尚未播出');
  }
  return parts.join('\n');
}

interface EpisodeProgressMatrixProps {
  season: SeasonCatalogDetail;
  selectedVersionKey?: string;
  onSelectVersionForMigrate?: (versionKey: string) => void;
  onMergeCluster?: (cluster: MergeableVersionCluster, targetGroup: string) => Promise<void>;
}

export function EpisodeProgressMatrix({
  season,
  selectedVersionKey,
  onSelectVersionForMigrate,
  onMergeCluster,
}: EpisodeProgressMatrixProps) {
  const [dismissedClusters, setDismissedClusters] = useState<string[]>([]);
  const [clusterTargetChoice, setClusterTargetChoice] = useState<Record<string, string>>({});
  const [clusterCustomTarget, setClusterCustomTarget] = useState<Record<string, string>>({});
  const [mergingClusterId, setMergingClusterId] = useState<string | null>(null);

  const epCount = Math.max(
    season.expected_episodes,
    ...season.versions.map((v) => v.cells.length),
    0
  );
  const epNumbers = Array.from({ length: epCount }, (_, idx) => idx + 1);
  const cellMinPx = epCount <= 16 ? 20 : epCount <= 26 ? 14 : 12;
  const denseGrid = epCount > 16;
  const stickyAction = epCount > 26;
  const visibleClusters = (season.mergeable_clusters ?? []).filter(
    (c) => !dismissedClusters.includes(c.cluster_id)
  );
  const showQuickMigrate = Boolean(onSelectVersionForMigrate);

  if (season.versions.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border-default bg-surface-subtle/50 px-4 py-8 text-center text-sm text-ink-muted">
        当前季尚未解析到可识别集号的视频文件
      </div>
    );
  }

  const handleMergeClick = async (cluster: MergeableVersionCluster) => {
    if (!onMergeCluster) return;
    const choice = clusterTargetChoice[cluster.cluster_id] ?? cluster.suggested_release_group;
    const resolved =
      choice === '__custom__' ? (clusterCustomTarget[cluster.cluster_id] ?? '').trim() : choice;
    if (!resolved) return;
    setMergingClusterId(cluster.cluster_id);
    try {
      await onMergeCluster(cluster, resolved);
    } finally {
      setMergingClusterId(null);
    }
  };

  const rowGridCols = showQuickMigrate
    ? 'grid-cols-[minmax(120px,156px)_1fr_54px_88px]'
    : 'grid-cols-[minmax(130px,176px)_1fr_64px]';

  return (
    <div className="space-y-2.5">
      <div className="rounded-xl border border-border-default surface-card overflow-hidden">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-3.5 py-2.5 bg-surface-subtle/60">
          <div className="flex items-center gap-2 text-xs font-medium text-ink-secondary">
            <Layers className="w-3.5 h-3.5 text-ink-muted" />
            <span>多版本发布进度</span>
            <span className="tabular-nums text-ink-muted">
              {season.versions.length} 个版本 · {season.aired_episodes}/{season.expected_episodes}{' '}
              集已播
            </span>
          </div>
          <div className="flex items-center gap-3 text-[11px] text-ink-muted">
            <span className="inline-flex items-center gap-1.5">
              <span className="h-2 w-4 rounded-full bg-indicator-good" />
              已入库
            </span>
            <span className="inline-flex items-center gap-1.5">
              <span className="h-2 w-4 rounded-full bg-indicator-neutral/30 dark:bg-indicator-neutral/35" />
              已播缺集
            </span>
            <span className="inline-flex items-center gap-1.5">
              <span className="h-2 w-4 rounded-full border border-dashed border-control-border" />
              未播出
            </span>
          </div>
        </div>

        <div className="overflow-x-auto">
          <div className={cn('min-w-full px-3.5 py-3 space-y-2', stickyAction && 'w-max')}>
            <div
              className={cn(
                'grid items-center gap-2.5 text-[11px] text-ink-muted font-medium',
                rowGridCols
              )}
            >
              <span>制作组 / 规格</span>
              <div
                className={cn(
                  'grid text-center tabular-nums',
                  denseGrid ? 'gap-0.5 text-[10px]' : 'gap-1'
                )}
                style={{
                  gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${cellMinPx}px, 1fr))`,
                }}
              >
                {epNumbers.map((ep) => (
                  <span key={ep} className="select-none">
                    {ep}
                  </span>
                ))}
              </div>
              <span className="text-right whitespace-nowrap">已入库</span>
              {showQuickMigrate && (
                <span
                  className={cn(
                    'text-right whitespace-nowrap',
                    stickyAction && 'sticky right-0 bg-surface-card pl-1.5'
                  )}
                >
                  单版迁移
                </span>
              )}
            </div>

            {season.versions.map((row) => {
              const isSelected = selectedVersionKey === row.version_key;
              return (
                <div
                  key={row.version_key}
                  className={cn(
                    'grid items-center gap-2.5 rounded-lg px-1.5 py-1.5 transition-colors',
                    rowGridCols,
                    isSelected
                      ? 'bg-surface-success/75 ring-1 ring-border-success'
                      : 'hover:bg-surface-subtle/70'
                  )}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1 min-w-0">
                      <span
                        className="truncate text-xs font-semibold text-ink-primary"
                        title={row.version_key}
                      >
                        {row.release_group}
                      </span>
                      {row.complete && (
                        <CheckCircle2
                          className="w-3.5 h-3.5 shrink-0 text-ink-success"
                          aria-label="已齐集"
                        />
                      )}
                    </div>
                    <div className="mt-0.5 flex flex-wrap items-center gap-1 text-[10px] text-ink-muted">
                      {row.quality && (
                        <span className="rounded px-1 py-0.2 bg-surface-badge border border-border-badge text-ink-badge">
                          {row.quality}
                        </span>
                      )}
                      {row.language && (
                        <span className="rounded px-1 py-0.2 bg-surface-badge border border-border-badge text-ink-badge truncate max-w-[96px]">
                          {row.language}
                        </span>
                      )}
                    </div>
                  </div>

                  <div
                    className={cn('grid items-center', denseGrid ? 'gap-0.5' : 'gap-1')}
                    style={{
                      gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${cellMinPx}px, 1fr))`,
                    }}
                  >
                    {row.cells.map((cell) => (
                      <div
                        key={cell.episode}
                        title={buildCellTooltip(cell)}
                        aria-label={`第 ${cell.episode} 集: ${cell.state}`}
                        className={cn(
                          'h-2.5 rounded-full transition-opacity duration-150 hover:opacity-80',
                          cell.state === 'present' && 'bg-indicator-good',
                          cell.state === 'aired_missing' &&
                            'bg-indicator-neutral/30 dark:bg-indicator-neutral/35',
                          cell.state === 'unaired' &&
                            'border border-dashed border-control-border bg-transparent'
                        )}
                      />
                    ))}
                  </div>

                  <div className="text-right tabular-nums text-xs font-semibold whitespace-nowrap">
                    <span className={cn(row.complete ? 'text-ink-success' : 'text-ink-primary')}>
                      {row.present_count}
                    </span>
                    <span className="text-ink-muted">/{row.expected_count}</span>
                  </div>

                  {showQuickMigrate && (
                    <div
                      className={cn(
                        'text-right',
                        stickyAction &&
                          'sticky right-0 pl-1.5 bg-surface-card group-hover:bg-surface-subtle'
                      )}
                    >
                      <button
                        type="button"
                        onClick={() => onSelectVersionForMigrate?.(row.version_key)}
                        className={cn(
                          'inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium whitespace-nowrap shrink-0 transition-colors',
                          isSelected
                            ? 'sf-btn-primary border-transparent'
                            : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                        )}
                      >
                        <ArrowRightLeft className="w-2.5 h-2.5 shrink-0" />
                        仅迁此版
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      </div>

      {visibleClusters.map((cluster) => {
        const choice = clusterTargetChoice[cluster.cluster_id] ?? cluster.suggested_release_group;
        const customVal = clusterCustomTarget[cluster.cluster_id] ?? '';
        const isMerging = mergingClusterId === cluster.cluster_id;
        const canSubmit = choice !== '__custom__' || customVal.trim().length > 0;
        return (
          <div
            key={cluster.cluster_id}
            className="rounded-xl border border-border-warning bg-surface-warning/75 p-3 space-y-2 text-xs"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                <GitMerge className="w-3.5 h-3.5 text-ink-warning shrink-0" />
                <span className="font-semibold text-ink-primary">
                  检测到连接词不一致的同源版本：
                </span>
                <span className="text-ink-secondary truncate">
                  {cluster.member_release_groups.join(' / ')}
                </span>
                <span className="rounded-md border border-border-success bg-surface-success px-1.5 py-0.5 text-[10px] font-semibold text-ink-success tabular-nums whitespace-nowrap">
                  {cluster.is_complementary ? '集数互补 · ' : ''}合并后{' '}
                  {cluster.combined_episode_count} 集
                </span>
              </div>
              <button
                type="button"
                onClick={() => setDismissedClusters((prev) => [...prev, cluster.cluster_id])}
                className="text-[11px] text-ink-muted hover:text-ink-primary whitespace-nowrap"
              >
                暂不处理
              </button>
            </div>

            {onMergeCluster && (
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-ink-muted shrink-0">统一命名为</span>
                <select
                  aria-label="选择合并目标制作组"
                  value={choice}
                  onChange={(e) =>
                    setClusterTargetChoice((prev) => ({
                      ...prev,
                      [cluster.cluster_id]: e.target.value,
                    }))
                  }
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                >
                  {cluster.member_release_groups.map((g) => (
                    <option key={g} value={g}>
                      {g}
                    </option>
                  ))}
                  <option value="__custom__">自定义制作组名称...</option>
                </select>
                {choice === '__custom__' && (
                  <input
                    type="text"
                    aria-label="自定义合并制作组名称"
                    value={customVal}
                    onChange={(e) =>
                      setClusterCustomTarget((prev) => ({
                        ...prev,
                        [cluster.cluster_id]: e.target.value,
                      }))
                    }
                    placeholder="输入目标制作组名"
                    className="w-44 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                  />
                )}
                <button
                  type="button"
                  disabled={isMerging || !canSubmit}
                  onClick={() => void handleMergeClick(cluster)}
                  className="sf-btn-primary inline-flex items-center gap-1 rounded-lg border px-3 py-1 text-xs font-semibold whitespace-nowrap disabled:opacity-50"
                >
                  {isMerging ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <GitMerge className="w-3 h-3" />
                  )}
                  就地规范合并
                </button>
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
