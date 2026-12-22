import type { AccountDriveRole } from '../../types/accounts';
import { driveRoleMeta, formatDriveRoleBadge } from './driveRoleHelpers';

export function DriveRoleBadge({
  role,
  readOnlyLock,
  variant = 'full',
  prefix,
}: {
  role?: AccountDriveRole | string;
  readOnlyLock?: boolean;
  variant?: 'full' | 'compact';
  prefix?: string;
}) {
  if (variant === 'compact' || typeof role === 'string') {
    const rawRole = typeof role === 'string' ? role : role?.role;
    const badge = formatDriveRoleBadge(rawRole);
    return (
      <span
        className={`shrink-0 rounded-[5px] px-1.5 py-0.5 font-mono text-[10.5px] font-medium ${badge.cls}`}
      >
        {prefix ? `${prefix}${badge.label}` : badge.label}
      </span>
    );
  }

  const m = driveRoleMeta(role);
  const cloudWritable = Boolean(role?.can_trash_move);
  return (
    <div className="inline-flex flex-wrap items-center gap-1">
      <span
        title={m.title}
        className={`inline-flex items-center rounded-[5px] border px-1.5 py-0.5 font-mono text-[11px] font-medium ${m.cls}`}
      >
        {m.label}
      </span>
      {cloudWritable && readOnlyLock ? (
        <span
          title="已开启本地只读锁，需写入请在账号管理关闭"
          className="inline-flex items-center rounded-[5px] border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning"
        >
          本地只读锁
        </span>
      ) : cloudWritable && !readOnlyLock ? (
        <span className="inline-flex items-center rounded-[5px] border border-border-default bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-success">
          可写入
        </span>
      ) : readOnlyLock ? (
        <span className="text-[10px] text-ink-muted">只读锁</span>
      ) : null}
    </div>
  );
}
