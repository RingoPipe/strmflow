import type { AccountDriveRole, DriveRecord, GoogleAccount } from '../../../../types';
import { DriveRoleBadge } from '../../DriveRoleBadge';
import { DRIVE_ROLE_TARGET_OPTIONS, getDriveRoleActionLabel } from './editAccountHelpers';
import type { EditAccountBusyAction, EditingAccountState } from './editAccountTypes';

interface SharedDriveRolesSectionProps {
  editingAcc: EditingAccountState;
  oauthAccounts: GoogleAccount[];
  sharedDrives: DriveRecord[];
  driveRoleMap: Map<string, AccountDriveRole>;
  busy: EditAccountBusyAction;
  onPatch: (patch: Partial<EditingAccountState>) => void;
  onToggleDrive: (driveId: string, checked: boolean) => void;
  onSelectAllDrives: () => void;
  onClearSelectedDrives: () => void;
  onApplyDriveRoles: () => void;
}

export function SharedDriveRolesSection({
  editingAcc,
  oauthAccounts,
  sharedDrives,
  driveRoleMap,
  busy,
  onPatch,
  onToggleDrive,
  onSelectAllDrives,
  onClearSelectedDrives,
  onApplyDriveRoles,
}: SharedDriveRolesSectionProps) {
  return (
    <div className="mt-3 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
            云端共享盘角色管理（指定管理员在线调整）
          </div>
          <div className="text-[11px] text-ink-muted">
            指定任意共享盘管理员账号，为当前账号（
            {editingAcc.auth_type === 'service_account' ? 'SA' : 'OAuth'}
            ）在线直加、修改或移除在各共享盘的云端角色
          </div>
        </div>
        <div className="inline-flex items-center gap-1.5 text-[11px]">
          <button
            type="button"
            onClick={onSelectAllDrives}
            className="text-blue-600 hover:underline dark:text-blue-400"
          >
            全选
          </button>
          <span className="text-ink-subtle">|</span>
          <button
            type="button"
            onClick={onClearSelectedDrives}
            className="text-ink-muted hover:underline dark:text-zinc-400"
          >
            清空
          </button>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">执行管理员：</span>
        <select
          aria-label="执行管理员"
          value={editingAcc.roleAdminId}
          onChange={(e) => onPatch({ roleAdminId: e.target.value })}
          className="h-8 flex-1 min-w-[200px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
        >
          <option value="">-- 请选择具备读写权限的共享盘管理员 --</option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name} ({a.email || a.id.slice(0, 8)}){a.read_only_lock ? ' [只读锁已开]' : ''}
            </option>
          ))}
        </select>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
        {sharedDrives.map((d) => {
          const checked = editingAcc.roleSelectedDriveIds.includes(d.drive_id);
          const cached = driveRoleMap.get(`${editingAcc.id}::${d.drive_id}`);
          return (
            <label
              key={d.drive_id}
              className={`flex items-center justify-between gap-2 rounded-md border px-2.5 py-1.5 text-xs cursor-pointer transition-colors ${
                checked
                  ? 'border-blue-400 bg-blue-50/70 dark:border-blue-700 dark:bg-blue-950/40'
                  : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 hover:border-slate-300 dark:hover:border-zinc-700'
              }`}
            >
              <span className="flex items-center gap-2 min-w-0">
                <input
                  type="checkbox"
                  checked={checked}
                  onChange={(e) => onToggleDrive(d.drive_id, e.target.checked)}
                  className="rounded border-slate-300 text-blue-600 focus:ring-blue-500"
                />
                <span className="truncate font-medium text-slate-800 dark:text-zinc-200">
                  {d.drive_name}
                </span>
              </span>
              <DriveRoleBadge role={cached?.role} variant="compact" />
            </label>
          );
        })}
      </div>

      <div className="flex flex-wrap items-center gap-2 pt-0.5">
        <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">设为角色：</span>
        <select
          aria-label="设为角色"
          value={editingAcc.roleTarget}
          onChange={(e) => onPatch({ roleTarget: e.target.value })}
          className="h-8 flex-1 min-w-[180px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
        >
          {DRIVE_ROLE_TARGET_OPTIONS.map((opt) => (
            <option key={opt.value} value={opt.value}>
              {opt.label}
            </option>
          ))}
        </select>
        <button
          type="button"
          disabled={
            busy === 'edit_drive_roles' ||
            !editingAcc.roleAdminId ||
            editingAcc.roleSelectedDriveIds.length === 0
          }
          onClick={onApplyDriveRoles}
          className="inline-flex h-8 shrink-0 items-center justify-center rounded-md bg-blue-600 hover:bg-blue-700 disabled:opacity-40 disabled:cursor-not-allowed px-3 text-xs font-medium text-white shadow-xs transition-colors"
        >
          {busy === 'edit_drive_roles'
            ? '应用中...'
            : `应用到所选 (${editingAcc.roleSelectedDriveIds.length})`}
        </button>
      </div>

      {editingAcc.roleResults.length > 0 && (
        <div
          role="status"
          aria-live="polite"
          className="space-y-1 rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2 text-[11px]"
        >
          {editingAcc.roleResults.map((r) => (
            <div key={r.drive_id} className="space-y-0.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="font-medium text-slate-700 dark:text-zinc-200">
                  {r.drive_name}
                </span>
                <div className="inline-flex items-center gap-1.5">
                  <span
                    className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                      r.ok
                        ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                        : 'bg-red-50 text-red-600 dark:bg-red-950/60 dark:text-red-300'
                    }`}
                  >
                    {getDriveRoleActionLabel(r.action)}
                  </span>
                  {r.effective_role && (
                    <DriveRoleBadge role={r.effective_role} variant="compact" prefix="实测：" />
                  )}
                </div>
              </div>
              {r.note && (
                <div className="text-[10.5px] text-amber-700 dark:text-amber-300">
                  提示：{r.note}
                </div>
              )}
              {r.error && (
                <div role="alert" className="text-[10.5px] text-red-600 dark:text-red-400">
                  {r.error}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
