import { Loader2, ShieldCheck } from 'lucide-react';
import type {
  DriveAdminCheckItem,
  DriveRecord,
  GoogleAccount,
  SaProvisionAuthMode,
} from '../../../types';
import { FieldSelect, FormRow, btnSecondaryCls, selectCls } from '../../UiPrimitives';
import { DriveCheckStatusBadge } from './DriveCheckStatusBadge';
import { ManualDriveGrantNotice } from './ManualDriveGrantNotice';
import {
  POOL_MODAL_DRIVE_ROLE_OPTIONS,
  WIZARD_DRIVE_ROLE_OPTIONS,
  formatOAuthAccountOptionLabel,
} from './saAuthHelpers';
import type { SaAuthModeVariant, SaDriveRoleOption } from './types';

export interface DriveAuthorizationSectionProps {
  variant: SaAuthModeVariant;
  authMode: SaProvisionAuthMode;
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  driveAdminAccountId: string;
  onDriveAdminAccountIdChange: (id: string) => void;
  driveRole: SaDriveRoleOption;
  onDriveRoleChange: (role: SaDriveRoleOption) => void;
  selectedDriveIds: string[];
  onToggleDrive: (driveId: string) => void;
  driveCheckMap: Map<string, DriveAdminCheckItem>;
  checkingDrives: boolean;
  onCheckDrives: () => Promise<void>;
  onClearDriveChecks: () => void;
}

export function DriveAuthorizationSection({
  variant,
  authMode,
  oauthAccounts,
  teamDrives,
  driveAdminAccountId,
  onDriveAdminAccountIdChange,
  driveRole,
  onDriveRoleChange,
  selectedDriveIds,
  onToggleDrive,
  driveCheckMap,
  checkingDrives,
  onCheckDrives,
  onClearDriveChecks,
}: DriveAuthorizationSectionProps) {
  const isDirectSa = authMode === 'direct_sa';
  const showDriveRoleAndTargets = isDirectSa || Boolean(driveAdminAccountId);

  if (variant === 'pool_modal') {
    return (
      <>
        <FormRow
          label={isDirectSa ? '共享盘管理员账号' : '共享盘管理员 (选填)'}
          required={isDirectSa}
          tip={
            isDirectSa
              ? '需要目标共享盘的管理员权限'
              : '留空则不操作共享盘，由你手动将群组添加到目标共享盘'
          }
        >
          <FieldSelect
            value={driveAdminAccountId}
            onChange={(e) => onDriveAdminAccountIdChange(e.target.value)}
            className={selectCls}
          >
            <option value="">
              {isDirectSa
                ? '-- 请选择共享盘管理员 OAuth 账号 --'
                : '不填写（手动将群组加入共享盘）'}
            </option>
            {oauthAccounts.map((a) => (
              <option key={a.id} value={a.id}>
                {formatOAuthAccountOptionLabel(a, false)}
              </option>
            ))}
          </FieldSelect>
        </FormRow>

        {showDriveRoleAndTargets && (
          <>
            <FormRow label="授予角色">
              <FieldSelect
                value={driveRole}
                onChange={(e) => onDriveRoleChange(e.target.value as SaDriveRoleOption)}
                className={selectCls}
              >
                {POOL_MODAL_DRIVE_ROLE_OPTIONS.map((opt) => (
                  <option key={opt.key} value={opt.key}>
                    {opt.label}
                  </option>
                ))}
              </FieldSelect>
            </FormRow>
            <FormRow label="目标共享盘" group>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                {teamDrives.map((d) => {
                  const checked = selectedDriveIds.includes(d.drive_id);
                  return (
                    <label
                      key={d.drive_id}
                      className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => onToggleDrive(d.drive_id)}
                      />
                      <span className="truncate">{d.drive_name}</span>
                    </label>
                  );
                })}
              </div>
            </FormRow>
          </>
        )}
      </>
    );
  }

  return (
    <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-2 bg-white dark:bg-zinc-900/30">
      <FormRow
        label={isDirectSa ? '共享盘管理员账号 (B)' : '共享盘管理员 (B · 选填)'}
        required={isDirectSa}
        tip={
          isDirectSa
            ? '需具备目标共享盘管理员权限及读写 OAuth 授权'
            : '留空则跳过自动加盘，选管理员后将自动授权勾选的共享盘'
        }
      >
        <div className="flex flex-wrap gap-2">
          <FieldSelect
            value={driveAdminAccountId}
            onChange={(e) => {
              onDriveAdminAccountIdChange(e.target.value);
              onClearDriveChecks();
            }}
            className={`${selectCls} flex-1 min-w-[240px]`}
          >
            <option value="">
              {isDirectSa
                ? '-- 请选择共享盘管理员 OAuth 账号 --'
                : '不填写（手动将群组加入共享盘）'}
            </option>
            {oauthAccounts.map((a) => (
              <option key={a.id} value={a.id}>
                {formatOAuthAccountOptionLabel(a, true)}
              </option>
            ))}
          </FieldSelect>
          {driveAdminAccountId && (
            <button
              type="button"
              disabled={checkingDrives}
              onClick={() => void onCheckDrives()}
              className={btnSecondaryCls}
            >
              {checkingDrives ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ShieldCheck className="h-3.5 w-3.5 text-indigo-600" />
              )}
              预检共享盘成员水位
            </button>
          )}
        </div>
      </FormRow>

      {showDriveRoleAndTargets && (
        <>
          <FormRow
            label="授予共享盘角色"
            tip="仅拉树与拉取元数据选「查看者」最安全；需要用 SA 并发云端去重或上传元数据时选「内容管理员」"
            group
          >
            <div className="flex flex-wrap gap-2">
              {WIZARD_DRIVE_ROLE_OPTIONS.map((r) => (
                <button
                  key={r.key}
                  type="button"
                  onClick={() => onDriveRoleChange(r.key)}
                  className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                    driveRole === r.key
                      ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                      : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                  }`}
                >
                  {r.label}
                </button>
              ))}
            </div>
          </FormRow>

          <FormRow label="目标共享盘" group>
            {teamDrives.length === 0 ? (
              <div className="text-xs text-ink-muted">
                暂无已添加的共享盘，请先在「账号列表」扫描并添加共享盘。
              </div>
            ) : (
              <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                {teamDrives.map((d) => {
                  const checked = selectedDriveIds.includes(d.drive_id);
                  const chk = driveCheckMap.get(d.drive_id);
                  return (
                    <label
                      key={d.drive_id}
                      className={`flex items-start gap-2.5 rounded-lg border px-3 py-2 cursor-pointer transition-colors ${
                        checked
                          ? 'border-indigo-400 bg-indigo-50/40 dark:border-indigo-700 dark:bg-indigo-950/25'
                          : 'border-slate-200 dark:border-zinc-800 hover:bg-slate-50 dark:hover:bg-zinc-900/50'
                      }`}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => onToggleDrive(d.drive_id)}
                        className="mt-0.5 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
                      />
                      <div className="flex-1 min-w-0 space-y-0.5">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100 truncate">
                            {d.drive_name}
                          </span>
                          {chk && <DriveCheckStatusBadge check={chk} />}
                        </div>
                        <div className="text-[11px] font-mono text-ink-muted truncate">
                          {d.drive_id}
                          {chk && !chk.error && (
                            <span className="ml-2 text-ink-muted">
                              (群组 {chk.group_members} · 直加SA {chk.direct_sa_members} · 剩{' '}
                              {chk.remaining_slots} 名额)
                            </span>
                          )}
                        </div>
                      </div>
                    </label>
                  );
                })}
              </div>
            )}
          </FormRow>
        </>
      )}

      {!driveAdminAccountId && !isDirectSa && <ManualDriveGrantNotice />}
    </div>
  );
}
