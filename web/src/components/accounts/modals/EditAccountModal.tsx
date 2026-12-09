import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight, ExternalLink } from 'lucide-react';
import type {
  AccountDriveRole,
  AccountDriveRoleUpdateItem,
  DriveRecord,
  GoogleAccount,
  GoogleAuthType,
  OAuthAppDraft,
} from '../../../types';
import { api } from '../../../api';
import {
  CopyButton,
  FieldInput,
  FieldTextarea,
  FormRow,
  Modal,
  SecretInput,
  Switch,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  textareaCls,
} from '../../UiPrimitives';
import {
  filterOAuthAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
} from '../accountFilters';
import { DriveRoleBadge } from '../DriveRoleBadge';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
  permsToScopeMode,
  type DriveScopeChoice,
} from '../oauthScopeHelpers';

interface EditingAccountState {
  id: string;
  name: string;
  email: string;
  auth_type: GoogleAuthType;
  client_id: string;
  client_secret: string;
  refresh_token: string;
  sa_private_key: string;
  qps_limit: string;
  enabled: boolean;
  read_only_lock: boolean;
  origDriveScope: DriveScopeChoice;
  origGcpSaBuilder: boolean;
  origOrgGroupAdmin: boolean;
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
  reauthRedirectUri: string;
  reauthUrl: string;
  reauthCallbackInput: string;
  showAdvancedReauth: boolean;
  roleAdminId: string;
  roleSelectedDriveIds: string[];
  roleTarget: string;
  roleResults: AccountDriveRoleUpdateItem[];
}

export function EditAccountModal({
  account,
  accounts,
  drives,
  accountDriveRoles,
  onClose,
  onRefreshAll,
  notify,
}: {
  account: GoogleAccount;
  accounts: GoogleAccount[];
  drives: DriveRecord[];
  accountDriveRoles: AccountDriveRole[];
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const sharedDrives = useMemo(() => filterSharedDrives(drives), [drives]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const driveRoleMap = useMemo(() => {
    const m = new Map<string, AccountDriveRole>();
    accountDriveRoles.forEach((r) => m.set(`${r.account_id}::${r.drive_id}`, r));
    return m;
  }, [accountDriveRoles]);

  const [busy, setBusy] = useState('');
  const [editingAcc, setEditingAcc] = useState<EditingAccountState>(() => {
    const perms = parseAccountOAuthPerms(account);
    const defaultAdmin =
      rwAdminAccounts.find((a) => a.id !== account.id)?.id ||
      rwAdminAccounts[0]?.id ||
      oauthAccounts.find((a) => a.id !== account.id)?.id ||
      oauthAccounts[0]?.id ||
      '';
    return {
      id: account.id,
      name: account.name,
      email: account.email || '',
      auth_type: account.auth_type || 'oauth',
      client_id: '',
      client_secret: '',
      refresh_token: '',
      sa_private_key: '',
      qps_limit: account.qps_limit ? String(account.qps_limit) : '',
      enabled: account.enabled !== false,
      read_only_lock: account.read_only_lock,
      origDriveScope: perms.driveScope,
      origGcpSaBuilder: perms.gcpSaBuilder,
      origOrgGroupAdmin: perms.orgGroupAdmin,
      driveScope: perms.driveScope,
      gcpSaBuilder: perms.gcpSaBuilder,
      orgGroupAdmin: perms.orgGroupAdmin,
      reauthRedirectUri: `${window.location.origin}/api/oauth/callback`,
      reauthUrl: '',
      reauthCallbackInput: '',
      showAdvancedReauth: false,
      roleAdminId: defaultAdmin,
      roleSelectedDriveIds: [],
      roleTarget: 'reader',
      roleResults: [],
    };
  });

  const editPermsChanged = Boolean(
    editingAcc.auth_type === 'oauth' &&
      (editingAcc.driveScope !== editingAcc.origDriveScope ||
        editingAcc.gcpSaBuilder !== editingAcc.origGcpSaBuilder ||
        editingAcc.orgGroupAdmin !== editingAcc.origOrgGroupAdmin)
  );

  const isBusy =
    busy === 'edit' ||
    busy === 'edit_reauth' ||
    busy === 'edit_exchange' ||
    busy === 'edit_drive_roles';

  const buildEditReauthDraft = (acc: EditingAccountState): OAuthAppDraft => {
    const perms = {
      driveScope: acc.driveScope,
      gcpSaBuilder: acc.gcpSaBuilder,
      orgGroupAdmin: acc.orgGroupAdmin,
    };
    const customScopes = buildCustomOAuthScopes(perms);
    const scopeMode = permsToScopeMode(perms);
    return {
      account_remark: acc.name.trim(),
      target_account_id: acc.id,
      reuse_account_id: acc.id,
      client_id: acc.client_id.trim(),
      client_secret: acc.client_secret.trim(),
      redirect_uri:
        acc.reauthRedirectUri.trim() || `${window.location.origin}/api/oauth/callback`,
      scope_mode: scopeMode,
      custom_scopes: customScopes,
    };
  };

  const handleSaveEdit = async () => {
    if (!editingAcc.name.trim()) {
      notify('error', '请填写账号备注名称');
      return;
    }
    setBusy('edit');
    try {
      const qps = editingAcc.qps_limit.trim() ? Number(editingAcc.qps_limit.trim()) : null;
      await api.saveAccount({
        id: editingAcc.id,
        name: editingAcc.name,
        auth_type: editingAcc.auth_type,
        client_id: editingAcc.client_id,
        client_secret: editingAcc.client_secret,
        refresh_token: editingAcc.refresh_token,
        sa_private_key: editingAcc.sa_private_key,
        qps_limit: qps && qps > 0 ? qps : null,
        enabled: editingAcc.enabled,
        read_only_lock: editingAcc.read_only_lock,
      });
      onClose();
      notify('success', '账号凭证已更新');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const handleSaveAndGenerateReauth = async () => {
    if (editingAcc.auth_type !== 'oauth') return;
    if (!editingAcc.name.trim()) {
      notify('error', '请填写账号备注名称');
      return;
    }
    const scopes = buildCustomOAuthScopes({
      driveScope: editingAcc.driveScope,
      gcpSaBuilder: editingAcc.gcpSaBuilder,
      orgGroupAdmin: editingAcc.orgGroupAdmin,
    });
    if (scopes.length === 0) {
      notify('error', '请至少保留一项 OAuth 授权权限');
      return;
    }
    setBusy('edit_reauth');
    try {
      const qps = editingAcc.qps_limit.trim() ? Number(editingAcc.qps_limit.trim()) : null;
      await api.saveAccount({
        id: editingAcc.id,
        name: editingAcc.name,
        auth_type: editingAcc.auth_type,
        client_id: editingAcc.client_id,
        client_secret: editingAcc.client_secret,
        refresh_token: editingAcc.refresh_token,
        sa_private_key: editingAcc.sa_private_key,
        qps_limit: qps && qps > 0 ? qps : null,
        enabled: editingAcc.enabled,
        read_only_lock: editingAcc.read_only_lock,
      });
      const res = await api.generateOAuthUrl(buildEditReauthDraft(editingAcc));
      setEditingAcc((prev) => ({ ...prev, reauthUrl: res.url }));
      notify('success', '已保存基础设置并生成重新授权链接，请点击下方链接完成 Google 授权');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '生成重新授权链接失败');
    } finally {
      setBusy('');
    }
  };

  const handleManualReauthExchange = async () => {
    if (!editingAcc.reauthCallbackInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('edit_exchange');
    try {
      const updated = await api.exchangeOAuthCode(
        editingAcc.reauthCallbackInput.trim(),
        buildEditReauthDraft(editingAcc)
      );
      onClose();
      notify('success', `已原位更新账号「${updated.name}」的授权权限与令牌`);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '回调换取令牌失败');
    } finally {
      setBusy('');
    }
  };

  const handleApplyDriveRoles = async () => {
    if (!editingAcc.roleAdminId) {
      notify('error', '请先选择具备共享盘管理权限的管理员账号');
      return;
    }
    if (editingAcc.roleSelectedDriveIds.length === 0) {
      notify('error', '请至少勾选一个目标共享盘');
      return;
    }
    setBusy('edit_drive_roles');
    try {
      const res = await api.updateAccountDriveRoles(
        editingAcc.id,
        editingAcc.roleAdminId,
        editingAcc.roleSelectedDriveIds,
        editingAcc.roleTarget
      );
      setEditingAcc((prev) => ({ ...prev, roleResults: res.results || [] }));
      const okCnt = (res.results || []).filter((r) => r.ok).length;
      const totalCnt = (res.results || []).length;
      if (okCnt === totalCnt) {
        notify('success', `已完成 ${okCnt}/${totalCnt} 个共享盘的云端角色调整并刷新缓存`);
      } else {
        notify('info', `共享盘角色调整完成：成功 ${okCnt}/${totalCnt}，详见下方逐盘结果`);
      }
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '调整共享盘角色失败');
    } finally {
      setBusy('');
    }
  };

  return (
    <Modal
      title={`编辑账号 - ${editingAcc.name}`}
      widthCls="max-w-2xl"
      onClose={() => !isBusy && onClose()}
      footer={
        <>
          <button
            type="button"
            disabled={isBusy}
            onClick={onClose}
            className={btnSecondaryCls}
          >
            {editingAcc.reauthUrl ? '关闭' : '取消'}
          </button>
          {editingAcc.auth_type === 'oauth' && !editPermsChanged && (
            <button
              type="button"
              disabled={isBusy}
              onClick={handleSaveAndGenerateReauth}
              className={btnSecondaryCls}
              title="沿用当前勾选权限生成 Google 重新授权链接（可用于刷新过期令牌）"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              {busy === 'edit_reauth' ? '生成中...' : '重新授权'}
            </button>
          )}
          {editingAcc.auth_type === 'oauth' && editPermsChanged ? (
            <button
              type="button"
              disabled={
                busy === 'edit_reauth' ||
                busy === 'edit_exchange' ||
                busy === 'edit_drive_roles'
              }
              onClick={handleSaveAndGenerateReauth}
              className={btnPrimaryCls}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              {busy === 'edit_reauth' ? '生成授权链接...' : '保存并生成授权链接'}
            </button>
          ) : (
            <button
              type="button"
              disabled={isBusy}
              onClick={handleSaveEdit}
              className={btnPrimaryCls}
            >
              {busy === 'edit' ? '保存中...' : '保存修改'}
            </button>
          )}
        </>
      }
    >
      <div className="space-y-1">
        <FormRow label="备注名称" required>
          <FieldInput
            value={editingAcc.name}
            onChange={(e) => setEditingAcc({ ...editingAcc, name: e.target.value })}
            className={inputCls}
          />
        </FormRow>
        {editingAcc.auth_type === 'service_account' ? (
          <FormRow label="替换 SA 私钥">
            <FieldTextarea
              rows={4}
              value={editingAcc.sa_private_key}
              onChange={(e) => setEditingAcc({ ...editingAcc, sa_private_key: e.target.value })}
              placeholder="留空保持原私钥不变"
              className={`${textareaCls} font-mono text-xs`}
            />
          </FormRow>
        ) : (
          <>
            <FormRow label="Client ID">
              <FieldInput
                value={editingAcc.client_id}
                onChange={(e) =>
                  setEditingAcc({ ...editingAcc, client_id: e.target.value, reauthUrl: '' })
                }
                placeholder="留空保持不变"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="Client Secret">
              <SecretInput
                value={editingAcc.client_secret}
                onChange={(v) =>
                  setEditingAcc({ ...editingAcc, client_secret: v, reauthUrl: '' })
                }
                placeholder="留空保持不变"
              />
            </FormRow>
            <FormRow label="Refresh Token">
              <SecretInput
                value={editingAcc.refresh_token}
                onChange={(v) => setEditingAcc({ ...editingAcc, refresh_token: v })}
                placeholder="留空保持不变"
              />
            </FormRow>
          </>
        )}
        <FormRow label="单号 QPS 上限" tip="留空则继承系统设置中的全局 Google QPS 上限">
          <FieldInput
            type="number"
            step="0.5"
            min="0.5"
            max="50"
            value={editingAcc.qps_limit}
            onChange={(e) => setEditingAcc({ ...editingAcc, qps_limit: e.target.value })}
            placeholder="留空继承全局默认"
            className={inputCls}
          />
        </FormRow>
        <FormRow label="账号启用">
          <div className="pt-1">
            <Switch
              checked={editingAcc.enabled}
              onChange={(v) => setEditingAcc({ ...editingAcc, enabled: v })}
              label={editingAcc.enabled ? '参与号池与同步调度' : '已禁用（不参与调度）'}
            />
          </div>
        </FormRow>
        <FormRow
          label="只读保护"
          tip="开启后仅允许读取，禁止修改或删除网盘文件；关闭后需确保凭证本身具备读写权限"
        >
          <div className="pt-1">
            <Switch
              checked={editingAcc.read_only_lock}
              onChange={(v) => setEditingAcc({ ...editingAcc, read_only_lock: v })}
              label={editingAcc.read_only_lock ? '仅只读' : '允许读写'}
            />
          </div>
        </FormRow>

        {/* OAuth 授权权限增删与原位重新授权 */}
        {editingAcc.auth_type === 'oauth' && (
          <div className="mt-3 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                  OAuth 授权权限范围
                </div>
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                  开启或关闭任意权限后，点击「保存并生成授权链接」即可通过 Google 重新授权原位生效（保留当前账号 ID 与网盘/号池绑定）
                </div>
              </div>
              {editPermsChanged && (
                <span className="rounded-full bg-amber-100 dark:bg-amber-950/70 px-2 py-0.5 text-[11px] font-medium text-amber-800 dark:text-amber-300">
                  权限已变更 · 需重新授权
                </span>
              )}
            </div>

            {/* Drive 权限三选一 */}
            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <span className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                Google Drive 访问
              </span>
              <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs">
                {(
                  [
                    { key: 'readonly', label: '只读 (readonly)' },
                    { key: 'readwrite', label: '读写与共享盘管理' },
                    { key: 'none', label: '不申请 Drive' },
                  ] as const
                ).map((opt) => {
                  const active = editingAcc.driveScope === opt.key;
                  return (
                    <button
                      key={opt.key}
                      type="button"
                      onClick={() =>
                        setEditingAcc({
                          ...editingAcc,
                          driveScope: opt.key,
                          read_only_lock: opt.key !== 'readwrite',
                          reauthUrl: '',
                        })
                      }
                      className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                        active
                          ? 'bg-blue-600 text-white shadow-xs'
                          : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                      }`}
                    >
                      {opt.label}
                    </button>
                  );
                })}
              </div>
            </div>

            {/* GCP 建号开关 */}
            <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
              <div>
                <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                  GCP 自动建 SA 权限{' '}
                  <code className="text-[11px] text-slate-500">(cloud-platform)</code>
                </div>
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                  用于自动创建 GCP 项目、批量签发与清理 Service Account 私钥
                </div>
              </div>
              <Switch
                checked={editingAcc.gcpSaBuilder}
                ariaLabel="GCP 自动建 SA 权限"
                onChange={(v) =>
                  setEditingAcc({ ...editingAcc, gcpSaBuilder: v, reauthUrl: '' })
                }
              />
            </div>

            {/* 域名组织群组开关 */}
            <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
              <div>
                <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                  域名组织群组管理{' '}
                  <code className="text-[11px] text-slate-500">(Cloud Identity / Directory)</code>
                </div>
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                  仅 Cloud Identity / Workspace 域名管理员账号需要开启
                </div>
              </div>
              <Switch
                checked={editingAcc.orgGroupAdmin}
                ariaLabel="域名组织群组管理"
                onChange={(v) =>
                  setEditingAcc({ ...editingAcc, orgGroupAdmin: v, reauthUrl: '' })
                }
              />
            </div>

            {buildCustomOAuthScopes({
              driveScope: editingAcc.driveScope,
              gcpSaBuilder: editingAcc.gcpSaBuilder,
              orgGroupAdmin: editingAcc.orgGroupAdmin,
            }).length === 0 && (
              <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
                请至少保留一项授权权限，否则无法生成有效的 Google OAuth 链接。
              </div>
            )}

            {/* 已生成的重新授权链接卡片 */}
            {editingAcc.reauthUrl && (
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                    重新授权链接已生成（完成后将自动原位更新当前账号）
                  </span>
                  <div className="inline-flex items-center gap-1.5">
                    <a
                      href={editingAcc.reauthUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex h-7 items-center gap-1 rounded-md bg-blue-600 hover:bg-blue-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      打开 Google 授权页
                    </a>
                    <CopyButton text={editingAcc.reauthUrl} label="复制链接" />
                  </div>
                </div>
                <div className="truncate rounded bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 px-2 py-1 font-mono text-[11px] text-slate-600 dark:text-zinc-300">
                  {editingAcc.reauthUrl}
                </div>
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                  打开后确认选中 <b>{editingAcc.email || editingAcc.name}</b> 并同意权限；网页回调成功后页面会自动刷新生效。
                </div>
              </div>
            )}

            {/* 折叠：自定义回调地址 / 桌面端手动粘贴回调 URL */}
            <div className="border-t border-slate-200/70 dark:border-zinc-800 pt-2">
              <button
                type="button"
                onClick={() =>
                  setEditingAcc({
                    ...editingAcc,
                    showAdvancedReauth: !editingAcc.showAdvancedReauth,
                  })
                }
                className="inline-flex items-center gap-1 text-[11px] font-medium text-slate-500 hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400"
              >
                {editingAcc.showAdvancedReauth ? (
                  <>
                    <ChevronDown className="h-3.5 w-3.5 shrink-0" />
                    <span>收起自定义回调 / 桌面端手动换取</span>
                  </>
                ) : (
                  <>
                    <ChevronRight className="h-3.5 w-3.5 shrink-0" />
                    <span>桌面端 / rclone 客户端（localhost 回调）？展开手动回调设置</span>
                  </>
                )}
              </button>
              {editingAcc.showAdvancedReauth && (
                <div className="mt-2 space-y-2 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-2.5">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                      回调 URI：
                    </span>
                    <input
                      value={editingAcc.reauthRedirectUri}
                      onChange={(e) =>
                        setEditingAcc({
                          ...editingAcc,
                          reauthRedirectUri: e.target.value,
                          reauthUrl: '',
                        })
                      }
                      className={`${inputCls} lg:h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
                    />
                    <button
                      type="button"
                      onClick={() =>
                        setEditingAcc({
                          ...editingAcc,
                          reauthRedirectUri: 'http://127.0.0.1:53682/',
                          reauthUrl: '',
                        })
                      }
                      className="h-7 rounded border border-slate-200 dark:border-zinc-700 px-2 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
                    >
                      rclone 本地回调
                    </button>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <input
                      value={editingAcc.reauthCallbackInput}
                      onChange={(e) =>
                        setEditingAcc({ ...editingAcc, reauthCallbackInput: e.target.value })
                      }
                      placeholder="如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=..."
                      className={`${inputCls} lg:h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
                    />
                    <button
                      type="button"
                      disabled={busy === 'edit_exchange'}
                      onClick={handleManualReauthExchange}
                      className="h-7 rounded-md bg-slate-800 hover:bg-slate-900 dark:bg-zinc-700 dark:hover:bg-zinc-600 px-2.5 text-[11px] font-medium text-white disabled:opacity-50"
                    >
                      {busy === 'edit_exchange' ? '换取中...' : '手动完成更新'}
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        {/* SA 令牌 Scope 自动联动提示 */}
        {editingAcc.auth_type === 'service_account' && (
          <div className="mt-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400">
            Service Account 通过本地私钥实时签发 JWT，令牌 Scope 直接联动上方「只读保护」开关（开启 ={' '}
            <code>drive.readonly</code>，关闭 = <code>drive</code>），无需网页重新授权。
          </div>
        )}

        {/* 统一：云端共享盘角色管理（SA 与普通 OAuth 账号通用） */}
        {sharedDrives.length > 0 && (
          <div className="mt-3 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                  云端共享盘角色管理（指定管理员在线调整）
                </div>
                <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                  指定任意共享盘管理员账号，为当前账号（
                  {editingAcc.auth_type === 'service_account' ? 'SA' : 'OAuth'}
                  ）在线直加、修改或移除在各共享盘的云端角色
                </div>
              </div>
              <div className="inline-flex items-center gap-1.5 text-[11px]">
                <button
                  type="button"
                  onClick={() =>
                    setEditingAcc({
                      ...editingAcc,
                      roleSelectedDriveIds: sharedDrives.map((d) => d.drive_id),
                    })
                  }
                  className="text-blue-600 hover:underline dark:text-blue-400"
                >
                  全选
                </button>
                <span className="text-slate-300 dark:text-zinc-700">|</span>
                <button
                  type="button"
                  onClick={() => setEditingAcc({ ...editingAcc, roleSelectedDriveIds: [] })}
                  className="text-slate-500 hover:underline dark:text-zinc-400"
                >
                  清空
                </button>
              </div>
            </div>

            {/* 执行操作的共享盘管理员 */}
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">
                执行管理员：
              </span>
              <select
                value={editingAcc.roleAdminId}
                onChange={(e) => setEditingAcc({ ...editingAcc, roleAdminId: e.target.value })}
                className="h-8 flex-1 min-w-[200px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
              >
                <option value="">-- 请选择具备读写权限的共享盘管理员 --</option>
                {oauthAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.name} ({a.email || a.id.slice(0, 8)})
                    {a.read_only_lock ? ' [只读锁已开]' : ''}
                  </option>
                ))}
              </select>
            </div>

            {/* 共享盘多选清单 + 当前云端角色 */}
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
                        onChange={(e) => {
                          const next = e.target.checked
                            ? [...editingAcc.roleSelectedDriveIds, d.drive_id]
                            : editingAcc.roleSelectedDriveIds.filter((x) => x !== d.drive_id);
                          setEditingAcc({ ...editingAcc, roleSelectedDriveIds: next });
                        }}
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

            {/* 目标角色与立即应用 */}
            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">
                设为角色：
              </span>
              <select
                value={editingAcc.roleTarget}
                onChange={(e) => setEditingAcc({ ...editingAcc, roleTarget: e.target.value })}
                className="h-8 flex-1 min-w-[180px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
              >
                <option value="reader">查看者 (reader · 只读)</option>
                <option value="commenter">评论者 (commenter)</option>
                <option value="writer">贡献者 (writer · 可上传新增)</option>
                <option value="fileOrganizer">内容管理员 (fileOrganizer · 可删改移)</option>
                <option value="organizer">管理员 (organizer · 可拉人改盘)</option>
                <option value="remove">移除个人直加权限 (remove)</option>
              </select>
              <button
                type="button"
                disabled={
                  busy === 'edit_drive_roles' ||
                  !editingAcc.roleAdminId ||
                  editingAcc.roleSelectedDriveIds.length === 0
                }
                onClick={handleApplyDriveRoles}
                className="inline-flex h-8 shrink-0 items-center justify-center rounded-md bg-blue-600 hover:bg-blue-700 disabled:opacity-40 disabled:cursor-not-allowed px-3 text-xs font-medium text-white shadow-xs transition-colors"
              >
                {busy === 'edit_drive_roles'
                  ? '应用中...'
                  : `应用到所选 (${editingAcc.roleSelectedDriveIds.length})`}
              </button>
            </div>

            {/* 逐盘执行反馈 */}
            {editingAcc.roleResults.length > 0 && (
              <div className="space-y-1 rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2 text-[11px]">
                {editingAcc.roleResults.map((r) => {
                  const actLabel =
                    r.action === 'created'
                      ? '已直加'
                      : r.action === 'updated'
                      ? '已更新'
                      : r.action === 'unchanged'
                      ? '已是目标角色'
                      : r.action === 'removed'
                      ? '已移除直加'
                      : r.action === 'not_direct'
                      ? '无直加记录'
                      : '失败';
                  return (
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
                            {actLabel}
                          </span>
                          {r.effective_role && (
                            <DriveRoleBadge
                              role={r.effective_role}
                              variant="compact"
                              prefix="实测："
                            />
                          )}
                        </div>
                      </div>
                      {r.note && (
                        <div className="text-[10.5px] text-amber-700 dark:text-amber-300">
                          提示：{r.note}
                        </div>
                      )}
                      {r.error && (
                        <div className="text-[10.5px] text-red-600 dark:text-red-400">
                          {r.error}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
    </Modal>
  );
}
