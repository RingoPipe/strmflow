import type { AccountDriveRole } from '../../types';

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

export function driveRoleMeta(role?: AccountDriveRole): {
  label: string;
  cls: string;
  title: string;
} {
  if (!role) {
    return {
      label: '未检测',
      cls: 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-500 dark:text-zinc-400',
      title: '尚未检测该账号在目标网盘的权限，点击上方「检测网盘权限」即可识别',
    };
  }
  const checkedAt = role.checked_at ? new Date(role.checked_at).toLocaleString() : '';
  switch (normalizeDriveRole(role.role)) {
    case 'manager':
      return {
        label: '管理员',
        cls: 'bg-purple-50 dark:bg-purple-950/50 border-purple-200/80 dark:border-purple-800/70 text-purple-700 dark:text-purple-300',
        title: `Google 共享盘管理员（完全读写/管理/去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'content_manager':
      return {
        label: '内容管理员',
        cls: 'bg-emerald-50 dark:bg-emerald-950/50 border-emerald-200/80 dark:border-emerald-800/70 text-emerald-700 dark:text-emerald-300',
        title: `Google 共享盘内容管理员（可读/上传/移动/回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'contributor':
      return {
        label: '贡献者',
        cls: 'bg-sky-50 dark:bg-sky-950/50 border-sky-200/80 dark:border-sky-800/70 text-sky-700 dark:text-sky-300',
        title: `Google 共享盘贡献者（可读/上传，不能移动或回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300',
        title: `Google 共享盘评论者（只读）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'viewer':
      return {
        label: '查看者',
        cls: 'bg-indigo-50 dark:bg-indigo-950/50 border-indigo-200/80 dark:border-indigo-800/70 text-indigo-700 dark:text-indigo-300',
        title: `Google 共享盘查看者（只读，适合全量拉树与并发拉元数据）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'bg-red-50 dark:bg-red-950/50 border-red-200/80 dark:border-red-800/70 text-red-700 dark:text-red-300',
        title: role.error || '该账号未加入此共享盘或无访问权限',
      };
    default:
      return {
        label: '检测失败',
        cls: 'bg-amber-50 dark:bg-amber-950/50 border-amber-200/80 dark:border-amber-800/70 text-amber-700 dark:text-amber-300',
        title: role.error || '权限探测请求异常',
      };
  }
}

export function formatDriveRoleBadge(role?: string): { label: string; cls: string } {
  switch (normalizeDriveRole(role)) {
    case 'manager':
      return {
        label: '管理员',
        cls: 'bg-purple-50 text-purple-700 dark:bg-purple-950/60 dark:text-purple-300',
      };
    case 'content_manager':
      return {
        label: '内容管理员',
        cls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
      };
    case 'contributor':
      return {
        label: '贡献者',
        cls: 'bg-cyan-50 text-cyan-700 dark:bg-cyan-950/60 dark:text-cyan-300',
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
    case 'viewer':
      return {
        label: '查看者',
        cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'bg-red-50 text-red-600 dark:bg-red-950/50 dark:text-red-300',
      };
    case 'error':
      return {
        label: '探测异常',
        cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300',
      };
    default:
      return {
        label: '未探测',
        cls: 'bg-slate-100 text-slate-500 dark:bg-zinc-800 dark:text-zinc-400',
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
      <span className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${badge.cls}`}>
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
        className={`inline-flex items-center rounded-full border px-2 py-0.5 text-[11px] font-medium ${m.cls}`}
      >
        {m.label}
      </span>
      {cloudWritable && readOnlyLock ? (
        <span
          title="云端已是内容管理员/管理员，但在 StrmFlow 开启了本地只读保护锁；如需参与云端去重或回传，请在账号管理关闭只读锁"
          className="inline-flex items-center rounded border border-amber-200 dark:border-amber-800/70 bg-amber-50/80 dark:bg-amber-950/40 px-1.5 py-0.5 text-[10px] font-medium text-amber-700 dark:text-amber-300"
        >
          本地只读锁
        </span>
      ) : cloudWritable && !readOnlyLock ? (
        <span className="inline-flex items-center rounded border border-emerald-200/80 dark:border-emerald-800/70 bg-emerald-50/60 dark:bg-emerald-950/30 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-300">
          可写入
        </span>
      ) : readOnlyLock ? (
        <span className="text-[10px] text-slate-400">只读锁</span>
      ) : null}
    </div>
  );
}
