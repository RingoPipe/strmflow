import type { AccountDriveRole } from '../../types';

type CanonicalDriveRole =
  | 'manager'
  | 'content_manager'
  | 'contributor'
  | 'commenter'
  | 'viewer'
  | 'no_access'
  | 'error'
  | 'unknown';

export function normalizeDriveRole(role?: string | null): CanonicalDriveRole {
  switch ((role || '').trim()) {
    case 'manager':
    case 'organizer':
      return 'manager';
    case 'content_manager':
    case 'fileOrganizer':
      return 'content_manager';
    case 'contributor':
    case 'writer':
      return 'contributor';
    case 'commenter':
      return 'commenter';
    case 'viewer':
    case 'reader':
      return 'viewer';
    case 'no_access':
      return 'no_access';
    case 'error':
      return 'error';
    default:
      return 'unknown';
  }
}

const NEUTRAL_ROLE_CLS = 'bg-surface-subtle border-border-default text-ink-secondary';

export function driveRoleMeta(role?: AccountDriveRole): {
  label: string;
  cls: string;
  title: string;
} {
  if (!role) {
    return {
      label: '未检测',
      cls: 'bg-surface-subtle border-border-subtle text-ink-muted',
      title: '尚未检测该账号在目标网盘的权限，点击上方「检测网盘权限」即可识别',
    };
  }
  const checkedAt = role.checked_at ? new Date(role.checked_at).toLocaleString() : '';
  switch (normalizeDriveRole(role.role)) {
    case 'manager':
      return {
        label: '管理员',
        cls: NEUTRAL_ROLE_CLS,
        title: `Google 共享盘管理员（完全读写/管理/去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'content_manager':
      return {
        label: '内容管理员',
        cls: NEUTRAL_ROLE_CLS,
        title: `Google 共享盘内容管理员（可读/上传/移动/回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'contributor':
      return {
        label: '贡献者',
        cls: NEUTRAL_ROLE_CLS,
        title: `Google 共享盘贡献者（可读/上传，不能移动或回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'bg-surface-subtle border-border-subtle text-ink-muted',
        title: `Google 共享盘评论者（只读）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'viewer':
      return {
        label: '查看者',
        cls: NEUTRAL_ROLE_CLS,
        title: `Google 共享盘查看者（只读，适合全量拉树与并发拉元数据）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'bg-surface-danger border-border-danger text-ink-danger',
        title: role.error || '该账号未加入此共享盘或无访问权限',
      };
    default:
      return {
        label: '检测失败',
        cls: 'bg-surface-warning border-border-warning text-ink-warning',
        title: role.error || '权限探测请求异常',
      };
  }
}

export function formatDriveRoleBadge(role?: string): { label: string; cls: string } {
  switch (normalizeDriveRole(role)) {
    case 'manager':
      return {
        label: '管理员',
        cls: 'border border-border-default bg-surface-subtle text-ink-primary',
      };
    case 'content_manager':
      return {
        label: '内容管理员',
        cls: 'border border-border-default bg-surface-subtle text-ink-secondary',
      };
    case 'contributor':
      return {
        label: '贡献者',
        cls: 'border border-border-default bg-surface-subtle text-ink-secondary',
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'border border-border-subtle bg-surface-subtle text-ink-muted',
      };
    case 'viewer':
      return {
        label: '查看者',
        cls: 'border border-border-default bg-surface-subtle text-ink-secondary',
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'border border-border-danger bg-surface-danger text-ink-danger',
      };
    case 'error':
      return {
        label: '探测异常',
        cls: 'border border-border-warning bg-surface-warning text-ink-warning',
      };
    default:
      return {
        label: '未探测',
        cls: 'border border-border-subtle bg-surface-subtle text-ink-muted',
      };
  }
}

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
