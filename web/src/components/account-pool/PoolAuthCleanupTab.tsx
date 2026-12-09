import {
  CheckCircle2,
  ExternalLink,
  Loader2,
  RefreshCw,
  ShieldOff,
} from 'lucide-react';
import { CleanupStageList } from '../CleanupStageList';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  btnDangerCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  useConfirm,
} from '../UiPrimitives';
import { PoolAuthCleanupReport } from './PoolAuthCleanupReport';
import type { AccountPoolsController } from './useAccountPools';

export function PoolAuthCleanupTab({ ctrl }: { ctrl: AccountPoolsController }) {
  const confirmDialog = useConfirm();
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
                <div className="text-xs text-slate-500 dark:text-zinc-400">
                  按共享盘、域名群组、GCP 云端 SA、本地记录顺序清理；需先执行 Dry-Run 预览核对清单，不删个人管理员或 GCP 项目。
                </div>

                <CleanupStageList
                  stages={[
                    {
                      id: 'stage-1',
                      title: '阶段 1 · 收回共享盘权限（直加 SA、域名群组与免费群组）',
                      badge: 'Drive API · 免人机',
                      checked: cleanRevokeDrive,
                      onToggle: (checked) => {
                        setCleanRevokeDrive(checked);
                        setCleanupReport(null);
                      },
                      children: cleanRevokeDrive ? (
                        <div className="space-y-2.5">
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
                      ) : undefined,
                    },
                    {
                      id: 'stage-2',
                      title: '阶段 2 · 群组清理（可选填关联群组邮箱）',
                      children: (
                        <div className="space-y-2.5">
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
                                          ? 'border-blue-500 bg-slate-100 text-blue-700 dark:bg-zinc-800 dark:text-blue-300'
                                          : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-slate-300'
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
                            <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-2">
                              <span>
                                免费 <code>@googlegroups.com</code> 群组可通过阶段 1 从共享盘移出；如需删除群成员请前往网页端。
                              </span>
                              <a
                                href={freeGroupManageUrl}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-1 rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
                              >
                                打开免费群成员页 <ExternalLink className="h-3.5 w-3.5" />
                              </a>
                            </div>
                          ) : (
                            <div className="flex flex-wrap gap-4 pt-1 text-xs">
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
                      ),
                    },
                    {
                      id: 'stage-3',
                      title: '阶段 3 · 删除 GCP 云端 Service Account（保留 GCP 项目本身）',
                      badge: 'IAM API · 仅删用户自建 SA',
                      checked: cleanDeleteGcpSas,
                      onToggle: (checked) => {
                        setCleanDeleteGcpSas(checked);
                        setCleanupReport(null);
                      },
                      children: cleanDeleteGcpSas ? (
                        <div className="space-y-2">
                          <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                            云端 SA 删除后本地私钥立即失效，建议同时勾选阶段 4 清理本地记录。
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
                      ) : undefined,
                    },
                    {
                      id: 'stage-4',
                      title: '阶段 4 · StrmFlow 本地记录清理（可选）',
                      children: (
                        <div className="flex flex-wrap gap-4 text-xs">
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
                      ),
                    },
                  ]}
                />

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
                      onClick={async () => {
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
                          !(await confirmDialog({
                            title: '执行号池清理',
                            message: `确认执行以下清理操作？\n\n• ${parts.join('\n• ')}\n\n已核对 Dry-Run 清单后点击确定继续。`,
                            confirmLabel: '确认清理',
                          }))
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
