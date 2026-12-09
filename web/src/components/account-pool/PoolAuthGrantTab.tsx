import {
  Check,
  CheckCircle2,
  ExternalLink,
  KeyRound,
  Loader2,
  RefreshCw,
  X,
} from 'lucide-react';
import type { SaProvisionAuthMode } from '../../types';
import { CopySaEmailsBox } from '../SaAutoProvisionTab';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import type { AccountPoolsController } from './useAccountPools';

export function PoolAuthGrantTab({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    notify,
    authMode,
    setAuthMode,
    authOrgAccId,
    setAuthOrgAccId,
    authGroupEmail,
    setAuthGroupEmail,
    authDriveAdminId,
    setAuthDriveAdminId,
    authDriveRole,
    setAuthDriveRole,
    authDriveIds,
    setAuthDriveIds,
    authBusy,
    authRunReport,
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    oauthAccounts,
    teamDrives,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    handleLoadOrgGroups,
    handleRunPoolGrant,
  } = ctrl;

  return (
              <div className="space-y-3">
                <FormRow label="授权模式" group>
                  <div className="flex flex-wrap gap-2">
                    {(
                      [
                        { key: 'org_group', label: '模式 1 · 域名组织群组 API' },
                        { key: 'free_group', label: '模式 2 · 免费群组 (@googlegroups)' },
                        { key: 'direct_sa', label: '模式 3 · 管理员直加 SA' },
                      ] as const
                    ).map((m) => (
                      <button
                        key={m.key}
                        type="button"
                        onClick={() => setAuthMode(m.key)}
                        className={`rounded-md border px-2.5 py-1 text-xs font-medium ${
                          authMode === m.key
                            ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                            : 'border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
                        }`}
                      >
                        {m.label}
                      </button>
                    ))}
                  </div>
                </FormRow>

                {authMode === 'org_group' && (
                  <>
                    <FormRow label="域名群组管理员" required>
                      <div className="flex gap-2">
                        <FieldSelect
                          value={authOrgAccId}
                          onChange={(e) => {
                            setAuthOrgAccId(e.target.value);
                            setOrgGroups([]);
                          }}
                          className={selectCls}
                        >
                          <option value="">-- 请选择域名群组管理员 OAuth 账号（角色 C）--</option>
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
                          读取已有群组
                        </button>
                      </div>
                    </FormRow>
                    <FormRow
                      label="组织群组邮箱"
                      required
                      tip="填写新建或已有域名群组邮箱（若不存在将自动创建）"
                    >
                      <div className="space-y-1.5">
                        <FieldInput
                          value={authGroupEmail}
                          onChange={(e) => setAuthGroupEmail(e.target.value)}
                          placeholder="sa-pool@your-domain.com"
                          className={`${inputCls} font-mono text-xs`}
                        />
                        {orgGroups.length > 0 && (
                          <div className="flex flex-wrap gap-1.5">
                            {orgGroups.map((g) => (
                              <button
                                key={g.email}
                                type="button"
                                onClick={() => setAuthGroupEmail(g.email)}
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
                  </>
                )}

                {authMode === 'free_group' && (
                  <FormRow
                    label="免费群组邮箱 (选填)"
                    tip="可留空仅输出分批复制清单，或填入 @googlegroups.com 群组邮箱"
                  >
                    <FieldInput
                      value={authGroupEmail}
                      onChange={(e) => setAuthGroupEmail(e.target.value)}
                      placeholder="your-group@googlegroups.com"
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                )}

                <FormRow
                  label={authMode === 'direct_sa' ? '共享盘管理员账号' : '共享盘管理员 (选填)'}
                  required={authMode === 'direct_sa'}
                  tip={
                    authMode === 'direct_sa'
                      ? '需要目标共享盘的管理员权限'
                      : '留空则不操作共享盘，由你手动将群组添加到目标共享盘'
                  }
                >
                  <FieldSelect
                    value={authDriveAdminId}
                    onChange={(e) => setAuthDriveAdminId(e.target.value)}
                    className={selectCls}
                  >
                    <option value="">
                      {authMode === 'direct_sa'
                        ? '-- 请选择共享盘管理员 OAuth 账号 --'
                        : '不填写（手动将群组加入共享盘）'}
                    </option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </FieldSelect>
                </FormRow>

                {(authMode === 'direct_sa' || authDriveAdminId) && (
                  <>
                    <FormRow label="授予角色">
                      <FieldSelect
                        value={authDriveRole}
                        onChange={(e) => setAuthDriveRole(e.target.value as any)}
                        className={selectCls}
                      >
                        <option value="reader">查看者 (Viewer · 只读拉树与拉元数据)</option>
                        <option value="fileOrganizer">
                          内容管理员 (Content Manager · 可去重与回传)
                        </option>
                        <option value="contributor">贡献者 (Contributor · 仅可读/上传)</option>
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
                                onChange={() =>
                                  setAuthDriveIds((prev) =>
                                    prev.includes(d.drive_id)
                                      ? prev.filter((x) => x !== d.drive_id)
                                      : [...prev, d.drive_id]
                                  )
                                }
                              />
                              <span className="truncate">{d.drive_name}</span>
                            </label>
                          );
                        })}
                      </div>
                    </FormRow>
                  </>
                )}

                <div className="flex justify-end pt-1">
                  <button
                    type="button"
                    disabled={authBusy}
                    onClick={() => void handleRunPoolGrant()}
                    className={btnPrimaryCls}
                  >
                    {authBusy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <KeyRound className="h-3.5 w-3.5" />
                    )}
                    执行授权
                  </button>
                </div>

                {authRunReport && (
                  <div className="space-y-3 rounded-lg border border-slate-200 dark:border-zinc-800 p-3 bg-slate-50/50 dark:bg-zinc-900/40 text-xs">
                    <div className="font-medium text-slate-800 dark:text-zinc-200">
                      执行结果：群组 +{authRunReport.group_members_added} · 网盘权限 +
                      {authRunReport.drive_perms_created} / 更新 {authRunReport.drive_perms_updated}{' '}
                      / 跳过 {authRunReport.drive_perms_skipped} · 错误 {authRunReport.errors.length}
                    </div>
                    {authRunReport.target_sa_emails.length > 0 && authMode === 'free_group' && (
                      <CopySaEmailsBox
                        emails={authRunReport.target_sa_emails}
                        groupEmail={authRunReport.group_email || undefined}
                        notify={notify}
                      />
                    )}
                    {authRunReport.steps.map((s, idx) => (
                      <div key={idx} className="flex items-start gap-1.5 text-[11px] text-slate-600 dark:text-zinc-400">
                        {s.ok ? (
                          <Check className="h-3.5 w-3.5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
                        ) : (
                          <X className="h-3.5 w-3.5 shrink-0 mt-0.5 text-red-600 dark:text-red-400" />
                        )}
                        <span>{s.message}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
  );
}
