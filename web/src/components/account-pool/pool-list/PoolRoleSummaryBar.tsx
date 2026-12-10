import { AlertTriangle, Check } from 'lucide-react';
import type { DriveRecord } from '../../../types';
import type { RoleBreakdown } from './poolListHelpers';

export interface PoolRoleSummaryBarProps {
  selectableDrives: DriveRecord[];
  activeRoleDriveId: string;
  activeRoleDrive: DriveRecord | undefined;
  roleBreakdown: RoleBreakdown;
  onSelectDrive: (driveId: string) => void;
}

export function PoolRoleSummaryBar({
  selectableDrives,
  activeRoleDriveId,
  activeRoleDrive,
  roleBreakdown,
  onSelectDrive,
}: PoolRoleSummaryBarProps) {
  const {
    roleMgr,
    roleCm,
    roleContrib,
    roleViewer,
    roleNoAccess,
    roleUnknown,
    writableUnlocked,
    cloudWritableLocked,
  } = roleBreakdown;

  return (
    <div className="px-4 py-2.5 bg-slate-50/70 dark:bg-zinc-900/50 border-b border-slate-200/80 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[11px] font-medium text-ink-muted">权限视图：</span>
        <select
          aria-label="权限视图网盘"
          value={activeRoleDriveId}
          onChange={(e) => onSelectDrive(e.target.value)}
          className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200"
        >
          {selectableDrives.map((d) => (
            <option key={d.drive_id} value={d.drive_id}>
              {d.drive_name}
            </option>
          ))}
        </select>
        {roleMgr > 0 && (
          <span className="rounded-full border border-purple-200 dark:border-purple-800/70 bg-purple-50 dark:bg-purple-950/50 px-2 py-0.5 text-[11px] font-medium text-purple-700 dark:text-purple-300">
            管理员 {roleMgr}
          </span>
        )}
        <span
          className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
            roleCm > 0
              ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-300'
              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-ink-muted'
          }`}
        >
          内容管理员 {roleCm}
        </span>
        {roleContrib > 0 && (
          <span className="rounded-full border border-sky-200 dark:border-sky-800/70 bg-sky-50 dark:bg-sky-950/50 px-2 py-0.5 text-[11px] font-medium text-sky-700 dark:text-sky-300">
            贡献者 {roleContrib}
          </span>
        )}
        <span
          className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
            roleViewer > 0
              ? 'border-indigo-200 dark:border-indigo-800/70 bg-indigo-50 dark:bg-indigo-950/50 text-indigo-700 dark:text-indigo-300'
              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-ink-muted'
          }`}
        >
          查看者 {roleViewer}
        </span>
        {roleNoAccess > 0 && (
          <span className="rounded-full border border-red-200 dark:border-red-800/70 bg-red-50 dark:bg-red-950/50 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300">
            无权限 {roleNoAccess}
          </span>
        )}
        {roleUnknown > 0 && (
          <span className="rounded-full border border-slate-200 dark:border-zinc-700 bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-ink-muted">
            未检测 {roleUnknown}
          </span>
        )}
      </div>
      <div className="text-[11px]">
        {writableUnlocked > 0 ? (
          <span className="inline-flex items-center gap-1 text-emerald-700 dark:text-emerald-300 font-medium">
            <Check className="h-3.5 w-3.5 shrink-0" />
            <span>{writableUnlocked} 个可写账号就绪（支持拉树 / 拉元数据 / 云端去重与回传）</span>
          </span>
        ) : cloudWritableLocked > 0 ? (
          <span className="inline-flex items-center gap-1 text-amber-700 dark:text-amber-300 font-medium">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span>
              有 {cloudWritableLocked}{' '}
              个云端内容管理员，但均开启了本地只读锁（关闭只读锁即可写入/去重）
            </span>
          </span>
        ) : roleViewer > 0 && roleUnknown === 0 ? (
          <span className="text-indigo-700 dark:text-indigo-300">
            只读并发池（可并发拉树与拉元数据；如需云端去重请另配「内容管理员」SA）
          </span>
        ) : (
          <span className="text-ink-muted">
            点击右上角「检测网盘权限」识别各成员在「{activeRoleDrive?.drive_name || '目标盘'}
            」中的真实角色
          </span>
        )}
      </div>
    </div>
  );
}
