import type { AccountDriveRole } from '../../types/accounts';

export type CanonicalDriveRole =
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
  let checkedAt = '';
  if (role.checked_at) {
    const parsedDate = new Date(role.checked_at);
    if (!Number.isNaN(parsedDate.getTime())) {
      checkedAt = parsedDate.toLocaleString();
    }
  }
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
