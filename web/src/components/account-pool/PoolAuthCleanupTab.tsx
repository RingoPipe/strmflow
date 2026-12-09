import {
  CheckCircle2,
  ExternalLink,
  Loader2,
  RefreshCw,
  ShieldOff,
} from 'lucide-react';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  btnDangerCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import { PoolAuthCleanupReport } from './PoolAuthCleanupReport';
import type { AccountPoolsController } from './useAccountPools';

export function PoolAuthCleanupTab({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    authModalPool,
    authOrgAccId,
    setAuthOrgAccId,
    authGcpAccId,
    setAuthGcpAccId,
    authGroupEmail,
    setAuthGroupEmail,
    authDriveAdminId,
    setAuthDriveAdminId,
    authDriveIds,
    setAuthDriveIds,
    authBusy,
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    cleanRevokeDrive,
    setCleanRevokeDrive,
    cleanRemoveOrgMembers,
    setCleanRemoveOrgMembers,
    cleanDeleteOrgGroup,
    setCleanDeleteOrgGroup,
    cleanDeleteGcpSas,
    setCleanDeleteGcpSas,
    cleanDeleteLocalSas,
    setCleanDeleteLocalSas,
    cleanDeletePool,
    setCleanDeletePool,
    cleanupReport,
    setCleanupReport,
    cleanupRunMode,
    cleanupElapsedSec,
    oauthAccounts,
    teamDrives,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    handleLoadOrgGroups,
    handleRunPoolCleanup,
  } = ctrl;

  if (!authModalPool) return null;

  return (
              <div className="space-y-3">
                <div className="rounded-lg border border-amber-200 dark:border-amber-800/70 bg-amber-50/60 dark:bg-amber-950/30 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
                  全官方 REST API 清理（无网页人机验证），按「共享盘 → 域名群组 → GCP 云端 SA → 本地记录」由外向内执行。必须先点击「步骤 1 · Dry-Run 预览」核对精确清单后再确认执行，绝不误删个人管理员或 GCP 项目本身。
                </div>

                {/* Stage 1: Shared Drive Permission Revoke */}
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2.5">
                  <label className="flex items-center justify-between gap-2 cursor-pointer">
                    <span className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
                      <input
                        type="checkbox"
                        checked={cleanRevokeDrive}
                        onChange={(e) => {
                          setCleanRevokeDrive(e.target.checked);
                          setCleanupReport(null);
                        }}
                      />
                      阶段 1 · 收回共享盘权限（支持直加 SA、域名群组与免费 @googlegroups.com）
                    </span>
                    <span className="text-[11px] text-emerald-600 dark:text-emerald-400">
                      Drive API · 免人机
                    </span>
                  </label>

                  {cleanRevokeDrive && (
                    <div className="space-y-2.5 pt-1 pl-5">
                      <FormRow label="共享盘管理员 (角色 B)" required>
                        <FieldSelect
                          value={authDriveAdminId}
                          onChange={(e) => {
                            setAuthDriveAdminId(e.target.value);
                            setCleanupReport(null);
                          }}
                          className={selectCls}
                        >
                          <option value="">-- 请选择共享盘管理员 OAuth 账号 --</option>
                          {oauthAccounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.name} ({a.email})
                            </option>
                          ))}
                        </FieldSelect>
                      </FormRow>
                      <FormRow label="目标共享盘" group>
                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                          {teamDrives.map((d) => {
                            const checked = authDriveIds.includes(d.drive_id);
                            return (
                              <label
                                key={d.drive_id}
                                className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                              >
                                <input
                                  type="checkbox"
                                  checked={checked}
                                  onChange={() => {
                                    setCleanupReport(null);
                                    setAuthDriveIds((prev) =>
                                      prev.includes(d.drive_id)
                                        ? prev.filter((x) => x !== d.drive_id)
                                        : [...prev, d.drive_id]
                                    );
                                  }}
                                />
                                <span className="truncate">{d.drive_name}</span>
                              </label>
                            );
                          })}
                        </div>
                      </FormRow>
                    </div>
                  )}
                </div>

                {/* Shared Group Email Selector (for Stage 1 & Stage 2) */}
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2.5">
                  <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                    阶段 2 · 群组清理（可选填关联群组邮箱）
                  </div>
                  <div className="space-y-2.5 pl-1">
                    <FormRow
                      label="域名群组管理员 (角色 C)"
                      tip="读取域名群组列表或清理域名群组时必填；免费群组可不选"
                    >
                      <div className="flex gap-2">
                        <FieldSelect
                          value={authOrgAccId}
                          onChange={(e) => {
                            setAuthOrgAccId(e.target.value);
                            setOrgGroups([]);
                            setCleanupReport(null);
                          }}
                          className={selectCls}
                        >
                          <option value="">-- 可选：域名群组管理员账号（角色 C）--</option>
                          {oauthAccounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.name} ({a.email})
                            </option>
                          ))}
                        </FieldSelect>
                        <button
                          type="button"
                          disabled={loadingOrgGroups || !authOrgAccId}
                          onClick={() => void handleLoadOrgGroups(authOrgAccId)}
                          className={`${btnSecondaryCls} shrink-0`}
                        >
                          {loadingOrgGroups ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <RefreshCw className="h-3.5 w-3.5" />
                          )}
                          读取群组
                        </button>
                      </div>
                    </FormRow>

                    <FormRow
                      label="群组邮箱 (选填)"
                      tip="阶段 1 会一并从共享盘踢出该群组；若是自有域名群组，下方可勾选移出成员或删除群组"
                    >
                      <div className="space-y-1.5">
                        <FieldInput
                          value={authGroupEmail}
                          onChange={(e) => {
                            setAuthGroupEmail(e.target.value);
                            setCleanupReport(null);
                          }}
                          placeholder="sa-pool@your-domain.com 或 xxx@googlegroups.com"
                          className={`${inputCls} font-mono text-xs`}
                        />
                        {orgGroups.length > 0 && (
                          <div className="flex flex-wrap gap-1.5">
                            {orgGroups.map((g) => (
                              <button
                                key={g.email}
                                type="button"
                                onClick={() => {
                                  setAuthGroupEmail(g.email);
                                  setCleanupReport(null);
                                }}
                                className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                                  authGroupEmail.trim().toLowerCase() === g.email.toLowerCase()
                                    ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                    : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-indigo-400'
                                }`}
                              >
                                {g.email}
                                {g.direct_members_count != null
                                  ? ` (${g.direct_members_count}人)`
                                  : ''}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    </FormRow>

                    {isFreeGroupEmailInput ? (
                      <div className="rounded-md border border-sky-200 dark:border-sky-800/70 bg-sky-50/70 dark:bg-sky-950/30 px-3 py-2 text-xs text-sky-800 dark:text-sky-300 flex flex-wrap items-center justify-between gap-2">
                        <span>
                          检测到免费 <code>@googlegroups.com</code> 群组：Google 无官方成员删除 API，但<b>阶段 1 可免人机一键将其从共享盘移出</b>，群内全部 SA 会立即失效。
                        </span>
                        <a
                          href={freeGroupManageUrl}
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 rounded border border-sky-300 dark:border-sky-700 bg-white dark:bg-zinc-900 px-2 py-1 text-[11px] font-medium text-sky-700 dark:text-sky-300 hover:bg-sky-100/70"
                        >
                          打开免费群成员页 <ExternalLink className="h-3 w-3" />
                        </a>
                      </div>
                    ) : (
                      <div className="flex flex-wrap gap-4 pt-1 pl-1 text-xs">
                        <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                          <input
                            type="checkbox"
                            checked={cleanRemoveOrgMembers}
                            onChange={(e) => {
                              setCleanRemoveOrgMembers(e.target.checked);
                              setCleanupReport(null);
                            }}
                          />
                          从该域名群组移出本号池 SA 成员（保留群组本身与人类群主）
                        </label>
                        <label className="inline-flex items-center gap-2 cursor-pointer text-red-700 dark:text-red-400">
                          <input
                            type="checkbox"
                            checked={cleanDeleteOrgGroup}
                            onChange={(e) => {
                              setCleanDeleteOrgGroup(e.target.checked);
                              setCleanupReport(null);
                            }}
                          />
                          同时永久删除该域名群组本身
                        </label>
                      </div>
                    )}
                  </div>
                </div>

                {/* Stage 3: GCP Cloud SA Deletion */}
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2.5">
                  <label className="flex items-center justify-between gap-2 cursor-pointer">
                    <span className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
                      <input
                        type="checkbox"
                        checked={cleanDeleteGcpSas}
                        onChange={(e) => {
                          setCleanDeleteGcpSas(e.target.checked);
                          setCleanupReport(null);
                        }}
                      />
                      阶段 3 · 删除 GCP 云端 Service Account（保留 GCP 项目本身，不损耗项目额度）
                    </span>
                    <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                      IAM API · 仅删用户自建 SA
                    </span>
                  </label>
                  {cleanDeleteGcpSas && (
                    <div className="pt-1 pl-5 space-y-2">
                      <div className="text-[11px] text-amber-700 dark:text-amber-300">
                        提示：GCP 云端 SA 删除后，本地保存的私钥立即永久失效，建议同时勾选下方「阶段 4」一并清理本地 SA 记录和号池。
                      </div>
                      <FormRow label="GCP 建号账号 (角色 A)" required>
                        <FieldSelect
                          value={authGcpAccId}
                          onChange={(e) => {
                            setAuthGcpAccId(e.target.value);
                            setCleanupReport(null);
                          }}
                          className={selectCls}
                        >
                          <option value="">-- 请选择带 cloud-platform 权限的账号 --</option>
                          {oauthAccounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.name} ({a.email})
                            </option>
                          ))}
                        </FieldSelect>
                      </FormRow>
                    </div>
                  )}
                </div>

                {/* Stage 4: Local StrmFlow Record Cleanup */}
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 space-y-2">
                  <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                    阶段 4 · StrmFlow 本地记录清理（可选）
                  </div>
                  <div className="flex flex-wrap gap-4 pl-1 text-xs">
                    <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                      <input
                        type="checkbox"
                        checked={cleanDeleteLocalSas}
                        onChange={(e) => {
                          setCleanDeleteLocalSas(e.target.checked);
                          setCleanupReport(null);
                        }}
                      />
                      删除 StrmFlow 本地 SA 记录（自动跳过被其他号池或网盘主账号引用的 SA）
                    </label>
                    <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                      <input
                        type="checkbox"
                        checked={cleanDeletePool}
                        onChange={(e) => {
                          setCleanDeletePool(e.target.checked);
                          setCleanupReport(null);
                        }}
                      />
                      同步删除本号池分组（关联网盘自动解绑，不影响网盘本身）
                    </label>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                  <button
                    type="button"
                    disabled={authBusy}
                    onClick={() => void handleRunPoolCleanup(true)}
                    className={btnSecondaryCls}
                  >
                    {cleanupRunMode === 'preview' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : null}
                    {cleanupRunMode === 'preview'
                      ? `正在 Dry-Run 预览 (${cleanupElapsedSec}s)...`
                      : '步骤 1 · Dry-Run 预览全部待清理项'}
                  </button>
                  {cleanupReport && !cleanupReport.dry_run && cleanupReport.errors.length === 0 ? (
                    <span className="inline-flex items-center gap-1.5 h-7 rounded-md border border-emerald-300 dark:border-emerald-700 bg-emerald-50 dark:bg-emerald-950/50 px-3 text-xs font-semibold text-emerald-700 dark:text-emerald-300">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      本次清理已执行完毕 ({cleanupReport.total_executed}/{cleanupReport.total_matched})
                    </span>
                  ) : (
                    <button
                      type="button"
                      disabled={
                        authBusy ||
                        !cleanupReport ||
                        !cleanupReport.dry_run ||
                        cleanupReport.total_matched === 0
                      }
                      onClick={() => {
                        if (!cleanupReport) return;
                        const parts: string[] = [];
                        if (cleanupReport.drive_matched > 0)
                          parts.push(`收回共享盘权限 ${cleanupReport.drive_matched} 条`);
                        if (cleanupReport.org_group_members_matched > 0)
                          parts.push(`域名群组移出 SA ${cleanupReport.org_group_members_matched} 个`);
                        if (cleanupReport.org_group_will_delete)
                          parts.push(`永久删除域名群组 ${cleanupReport.org_group_email}`);
                        if (cleanupReport.gcp_sas_matched > 0)
                          parts.push(`删除 GCP 云端 SA ${cleanupReport.gcp_sas_matched} 个`);
                        if (cleanupReport.local_sas_matched > 0)
                          parts.push(`删除本地 SA 记录 ${cleanupReport.local_sas_matched} 个`);
                        if (cleanupReport.pool_will_delete)
                          parts.push(`删除号池「${authModalPool.name}」`);
                        if (
                          !confirm(
                            `确认执行以下清理操作？\n\n• ${parts.join('\n• ')}\n\n已核对 Dry-Run 清单后点击确定继续。`
                          )
                        ) {
                          return;
                        }
                        void handleRunPoolCleanup(false);
                      }}
                      className={btnDangerCls}
                    >
                      {cleanupRunMode === 'execute' ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldOff className="h-3.5 w-3.5" />
                      )}
                      {cleanupRunMode === 'execute'
                        ? `正在执行云端清理 (${cleanupElapsedSec}s)...`
                        : `步骤 2 · 确认执行清理 (${cleanupReport?.dry_run ? cleanupReport.total_matched : 0})`}
                    </button>
                  )}
                </div>

                <PoolAuthCleanupReport ctrl={ctrl} />
              </div>
  );
}
