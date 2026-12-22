import type { AccountHealthSnapshot, PoolScheduleStrategy } from '../../types';
export { formatNodeScale } from '../../utils/format';
export { DriveRoleBadge, driveRoleMeta } from '../accounts/DriveRoleBadge';

export interface PoolScalePreset {
  key: string;
  label: string;
  rangeLabel: string;
  concurrency: number;
  concurrencyRange: string;
  saRange: string;
  minSa: number;
  gcpProjects: string;
  eta: string;
}

export const POOL_SCALE_PRESETS: PoolScalePreset[] = [
  {
    key: 'small',
    label: '< 2 万',
    rangeLabel: '轻量盘 (< 2 万节点)',
    concurrency: 4,
    concurrencyRange: '3～4',
    saRange: '4～5 个',
    minSa: 4,
    gcpProjects: '1 个项目',
    eta: '10～18 秒',
  },
  {
    key: 'medium',
    label: '2～10 万',
    rangeLabel: '中盘 (2 万～10 万节点)',
    concurrency: 10,
    concurrencyRange: '6～10',
    saRange: '8～12 个',
    minSa: 8,
    gcpProjects: '1 个项目',
    eta: '25～55 秒',
  },
  {
    key: 'medium_large',
    label: '10～30 万',
    rangeLabel: '中大盘 (10 万～30 万节点)',
    concurrency: 14,
    concurrencyRange: '10～14',
    saRange: '15～20 个',
    minSa: 14,
    gcpProjects: '1 个项目',
    eta: '50 秒～1.8 分钟',
  },
  {
    key: 'large',
    label: '30～60 万',
    rangeLabel: '大盘 (30 万～60 万节点)',
    concurrency: 16,
    concurrencyRange: '16～20',
    saRange: '20～25 个',
    minSa: 18,
    gcpProjects: '1 个项目',
    eta: '1.4～2.5 分钟',
  },
  {
    key: 'xlarge',
    label: '60 万+',
    rangeLabel: '超大盘 (60 万～200 万+ 节点)',
    concurrency: 24,
    concurrencyRange: '20～32',
    saRange: '25～40 个',
    minSa: 24,
    gcpProjects: '1～2 个项目拆分',
    eta: '2.5～8 分钟',
  },
];

export function recommendPoolSizing(nodes: number): {
  preset: PoolScalePreset;
  adaptiveCap: number;
} {
  if (nodes <= 0) {
    return { preset: POOL_SCALE_PRESETS[2], adaptiveCap: 16 };
  }
  if (nodes < 20_000) {
    return { preset: POOL_SCALE_PRESETS[0], adaptiveCap: 4 };
  }
  if (nodes < 100_000) {
    const cap = Math.max(5, Math.min(10, Math.ceil(nodes / 6_000)));
    return { preset: POOL_SCALE_PRESETS[1], adaptiveCap: cap };
  }
  if (nodes < 300_000) {
    const cap = Math.max(10, Math.min(16, Math.ceil(nodes / 15_000)));
    return { preset: POOL_SCALE_PRESETS[2], adaptiveCap: cap };
  }
  if (nodes < 600_000) {
    return { preset: POOL_SCALE_PRESETS[3], adaptiveCap: 20 };
  }
  if (nodes < 1_200_000) {
    return { preset: POOL_SCALE_PRESETS[4], adaptiveCap: 24 };
  }
  return { preset: POOL_SCALE_PRESETS[4], adaptiveCap: 32 };
}

export function strategyLabel(s: PoolScheduleStrategy): string {
  switch (s) {
    case 'least_inflight':
      return '最小并发 + 健康度优先';
    case 'round_robin':
      return '轮询分发';
    case 'failover':
      return '主备故障转移';
    default:
      return s;
  }
}

export interface HealthBadgeProps {
  health?: AccountHealthSnapshot;
  activeDriveId?: string;
  driveNamesById?: Map<string, string>;
}

export function HealthBadge({ health, activeDriveId, driveNamesById }: HealthBadgeProps) {
  const deniedDrives = health?.denied_drives ?? [];
  const isRestricted =
    health?.status === 'restricted' ||
    ((!health?.status || health.status === 'healthy') && deniedDrives.length > 0);

  if (isRestricted) {
    const isCurrentDriveDenied = Boolean(activeDriveId && deniedDrives.includes(activeDriveId));
    const affectedLabels = deniedDrives
      .map((driveId) => driveNamesById?.get(driveId) || driveId)
      .join('、');
    const tooltip = affectedLabels
      ? `受限网盘：${affectedLabels}（读取受限）· 点击重置健康可立即恢复`
      : '部分网盘读取受限 · 点击重置健康可立即恢复';
    return (
      <span
        title={tooltip}
        className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-warning cursor-help"
      >
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 rounded-full bg-amber-600 dark:bg-amber-400 shrink-0"
        />
        {isCurrentDriveDenied ? '当前盘受限' : '部分受限'}
      </span>
    );
  }
  if (!health || health.status === 'healthy') {
    return (
      <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-secondary">
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 rounded-full bg-emerald-600 dark:bg-emerald-400 shrink-0"
        />
        健康
      </span>
    );
  }
  if (health.status === 'cooling') {
    return (
      <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-warning tabular-nums">
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 rounded-full bg-amber-600 dark:bg-amber-400 shrink-0"
        />
        冷却中 {health.cooldown_remaining_secs}s
      </span>
    );
  }
  if (health.status === 'dead') {
    return (
      <span
        title={health.dead_reason || '凭据失效，请重新授权'}
        className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-danger"
      >
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 rounded-full bg-red-600 dark:bg-red-400 shrink-0"
        />
        授权失效
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-muted">
      <span aria-hidden="true" className="h-1.5 w-1.5 rounded-full bg-ink-subtle shrink-0" />
      已禁用
    </span>
  );
}
