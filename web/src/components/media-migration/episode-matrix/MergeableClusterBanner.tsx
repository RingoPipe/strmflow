import { GitMerge, Loader2 } from 'lucide-react';
import type { MergeableVersionCluster } from '../../../types/mediaCatalog';

export interface MergeableClusterBannerProps {
  cluster: MergeableVersionCluster;
  choice: string;
  customValue: string;
  isMerging: boolean;
  canMerge: boolean;
  onDismiss: () => void;
  onChoiceChange: (value: string) => void;
  onCustomValueChange: (value: string) => void;
  onMerge: () => void;
}

export function MergeableClusterBanner({
  cluster,
  choice,
  customValue,
  isMerging,
  canMerge,
  onDismiss,
  onChoiceChange,
  onCustomValueChange,
  onMerge,
}: MergeableClusterBannerProps) {
  const canSubmit = choice !== '__custom__' || customValue.trim().length > 0;

  return (
    <div
      role="region"
      aria-label="同源版本合并建议"
      className="rounded-xl border border-border-warning bg-surface-warning/75 p-3 space-y-2 text-xs"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 min-w-0">
          <GitMerge className="w-3.5 h-3.5 text-ink-warning shrink-0" aria-hidden="true" />
          <span className="font-semibold text-ink-primary">检测到连接词不一致的同源版本：</span>
          <span className="text-ink-secondary truncate">
            {cluster.member_release_groups.join(' / ')}
          </span>
          <span className="rounded-md border border-border-success bg-surface-success px-1.5 py-0.5 text-[10px] font-semibold text-ink-success tabular-nums whitespace-nowrap">
            {cluster.is_complementary ? '集数互补 · ' : ''}合并后 {cluster.combined_episode_count}{' '}
            集
          </span>
        </div>
        <button
          type="button"
          onClick={onDismiss}
          className="text-[11px] text-ink-muted hover:text-ink-primary whitespace-nowrap"
        >
          暂不处理
        </button>
      </div>

      {canMerge && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-ink-muted shrink-0">统一命名为</span>
          <select
            aria-label="选择合并目标制作组"
            value={choice}
            onChange={(e) => onChoiceChange(e.target.value)}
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
              value={customValue}
              onChange={(e) => onCustomValueChange(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && canSubmit && !isMerging) {
                  e.preventDefault();
                  onMerge();
                }
              }}
              placeholder="输入目标制作组名"
              className="w-44 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
            />
          )}
          <button
            type="button"
            disabled={isMerging || !canSubmit}
            aria-busy={isMerging || undefined}
            onClick={onMerge}
            className="sf-btn-primary inline-flex items-center gap-1 rounded-lg border px-3 py-1 text-xs font-semibold whitespace-nowrap disabled:opacity-50"
          >
            {isMerging ? (
              <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
            ) : (
              <GitMerge className="w-3 h-3" aria-hidden="true" />
            )}
            就地规范合并
          </button>
        </div>
      )}
    </div>
  );
}
