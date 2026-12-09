import { ChevronDown, ChevronRight } from 'lucide-react';
import type { AccountPool } from '../../../types';
import { formatNodeScale } from '../../../utils/formatters';
import { strategyLabel } from '../poolScalePresets';
import type { PoolDriveSelection } from './poolListHelpers';

export interface PoolCardTitleProps {
  pool: AccountPool;
  isCollapsed: boolean;
  healthyCount: number;
  memberCount: number;
  boundDrivesCount: number;
  maxBoundNodes: number;
  poolRec: PoolDriveSelection['poolRec'];
  onToggleCollapsed: (poolId: string) => void;
}

export function PoolCardTitle({
  pool,
  isCollapsed,
  healthyCount,
  memberCount,
  boundDrivesCount,
  maxBoundNodes,
  poolRec,
  onToggleCollapsed,
}: PoolCardTitleProps) {
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <button
        type="button"
        onClick={() => onToggleCollapsed(pool.id)}
        aria-expanded={!isCollapsed}
        title={isCollapsed ? '点击展开号池成员明细' : '点击折叠号池成员明细'}
        className="inline-flex items-center gap-1.5 rounded-md -ml-1.5 px-1.5 py-0.5 text-left hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors"
      >
        {isCollapsed ? (
          <ChevronRight className="h-4 w-4 text-ink-muted shrink-0" />
        ) : (
          <ChevronDown className="h-4 w-4 text-ink-muted shrink-0" />
        )}
        <span className="font-semibold text-slate-900 dark:text-zinc-100">{pool.name}</span>
      </button>
      <span className="rounded-full bg-blue-50 dark:bg-blue-950/50 border border-blue-200/80 dark:border-blue-800/70 px-2 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300">
        {strategyLabel(pool.strategy)}
      </span>
      <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-mono text-slate-600 dark:text-zinc-300">
        可用 {healthyCount}/{memberCount} · 冷却基准 {pool.cooldown_base_secs}s
      </span>
      {boundDrivesCount > 0 && (
        <span
          title={
            poolRec
              ? `已绑定 ${boundDrivesCount} 个网盘（最大约 ${formatNodeScale(maxBoundNodes)} 节点）`
              : `已绑定 ${boundDrivesCount} 个网盘`
          }
          className="rounded-full bg-indigo-50 dark:bg-indigo-950/50 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 text-[11px] text-indigo-700 dark:text-indigo-300"
        >
          已绑 {boundDrivesCount} 盘
          {maxBoundNodes > 0 ? ` · 最大 ${formatNodeScale(maxBoundNodes)} 节点` : ''}
        </span>
      )}
      {isCollapsed && <span className="text-[11px] font-normal text-ink-muted">已折叠</span>}
      {!isCollapsed && pool.description && (
        <span className="text-xs font-normal text-ink-muted">{pool.description}</span>
      )}
    </span>
  );
}
