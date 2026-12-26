import type { AccountHealthSnapshot } from '../../types/accounts';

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
    const remainingSecs = Number.isFinite(health.cooldown_remaining_secs)
      ? Math.max(0, Math.round(health.cooldown_remaining_secs))
      : 0;
    return (
      <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-warning tabular-nums">
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 rounded-full bg-amber-600 dark:bg-amber-400 shrink-0"
        />
        冷却中 {remainingSecs}s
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
