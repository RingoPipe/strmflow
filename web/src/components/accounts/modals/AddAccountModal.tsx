import { useMemo, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import type { AppConfig, GoogleAccount, OAuthAppDraft } from '../../../types';
import { api } from '../../../api';
import {
  CopyButton,
  FieldInput,
  FieldSelect,
  FieldTextarea,
  FormRow,
  Modal,
  SecretInput,
  Switch,
  UnderlineTabs,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  textareaCls,
} from '../../UiPrimitives';
import { filterOAuthAccounts } from '../accountFilters';
import { GcpApiEnableCard } from '../GcpApiEnableCard';
import {
  buildCustomOAuthScopes,
  permsToScopeMode,
  scopeModeToOAuthPerms,
  type OAuthPermSelection,
} from '../oauthScopeHelpers';
import { getErrorMessage } from '../../../utils/error';

export function AddAccountModal({
  config,
  accounts,
  initialScopeMode,
  onClose,
  onRefreshAll,
  notify,
}: {
  config: AppConfig;
  accounts: GoogleAccount[];
  initialScopeMode?: OAuthAppDraft['scope_mode'];
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const [addTab, setAddTab] = useState<'oauth' | 'rclone' | 'manual'>('oauth');
  const [busy, setBusy] = useState('');

  const [draft, setDraft] = useState<OAuthAppDraft>(() => {
    const scopeMode = initialScopeMode || config.oauth_draft?.scope_mode || 'readonly';
    const defaultRemark = initialScopeMode
      ? initialScopeMode === 'gcp_sa_builder'
        ? 'GCP SA 建号账号'
        : initialScopeMode === 'org_group_admin'
        ? '域名群组管理员'
        : initialScopeMode === 'readwrite'
        ? '共享盘管理员账号'
        : 'Google 账号'
      : config.oauth_draft?.account_remark || 'Google 账号';
    const reuseAccountId = initialScopeMode
      ? config.oauth_draft?.reuse_account_id || oauthAccounts[0]?.id || ''
      : config.oauth_draft?.reuse_account_id || '';
    return {
      account_remark: defaultRemark,
      reuse_account_id: reuseAccountId,
      client_id: config.oauth_draft?.client_id || '',
      client_secret: config.oauth_draft?.client_secret || '',
      redirect_uri:
        config.oauth_draft?.redirect_uri || `${window.location.origin}/api/oauth/callback`,
      scope_mode: scopeMode,
    };
  });

  const [addPerms, setAddPerms] = useState<OAuthPermSelection>(() =>
    scopeModeToOAuthPerms(initialScopeMode || config.oauth_draft?.scope_mode || 'readonly')
  );
  const [callbackUrlInput, setCallbackUrlInput] = useState('');

  const [rcloneConf, setRcloneConf] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);

  const [manualAcc, setManualAcc] = useState({
    name: '',
    client_id: '',
    client_secret: '',
    refresh_token: '',
    read_only_lock: true,
  });

  const buildAddOAuthDraft = (): OAuthAppDraft => {
    const customScopes = buildCustomOAuthScopes(addPerms);
    return {
      ...draft,
      scope_mode: permsToScopeMode(addPerms),
      custom_scopes: customScopes,
    };
  };

  const handleOpenOAuth = async () => {
    const customScopes = buildCustomOAuthScopes(addPerms);
    if (customScopes.length === 0) {
      notify('error', '请至少选择一项 OAuth 授权权限');
      return;
    }
    setBusy('oauth');
    try {
      const res = await api.generateOAuthUrl(buildAddOAuthDraft());
      window.open(res.url, '_blank', 'noopener,noreferrer');
      notify('info', '已打开 Google 授权窗口');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleExchangeCode = async () => {
    if (!callbackUrlInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('exchange');
    try {
      const acc = await api.exchangeOAuthCode(callbackUrlInput.trim(), buildAddOAuthDraft());
      setCallbackUrlInput('');
      onClose();
      notify('success', `已绑定账号 ${acc.email || acc.name}`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleImportRclone = async () => {
    if (!rcloneConf.trim()) {
      notify('error', '请粘贴 rclone.conf 内容');
      return;
    }
    setBusy('rclone');
    try {
      const res = await api.importRcloneConf(rcloneConf, rcloneReadonly, rcloneAutoDrives);
      setRcloneConf('');
      onClose();
      notify('success', `导入账号 ${res.accounts_added} 个，共享盘 ${res.drives_added} 个`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleSaveManual = async () => {
    if (
      !manualAcc.name.trim() ||
      !manualAcc.client_id.trim() ||
      !manualAcc.client_secret.trim() ||
      !manualAcc.refresh_token.trim()
    ) {
      notify('error', '请填写完整字段');
      return;
    }
    setBusy('manual');
    try {
      await api.saveAccount(manualAcc);
      onClose();
      notify('success', '账号已保存');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <Modal title="添加 Google 账号凭证" widthCls="max-w-2xl" onClose={onClose}>
      <UnderlineTabs
        tabs={[
          { key: 'oauth', label: 'Google OAuth 在线授权' },
          { key: 'rclone', label: '导入 rclone.conf' },
          { key: 'manual', label: '手动录入 Token' },
        ]}
        active={addTab}
        onChange={setAddTab}
      />

      {addTab === 'oauth' && (
        <div className="space-y-1">
          <FormRow label="账号备注">
            <FieldInput
              value={draft.account_remark}
              onChange={(e) => setDraft({ ...draft, account_remark: e.target.value })}
              className={inputCls}
            />
          </FormRow>
          {oauthAccounts.length > 0 && (
            <FormRow
              label="复用已有应用凭证"
              tip="共用同一 OAuth 客户端时可选已有账号，下方密钥可留空自动复用"
            >
              <FieldSelect
                value={draft.reuse_account_id || ''}
                onChange={(e) => setDraft({ ...draft, reuse_account_id: e.target.value })}
                className={selectCls}
              >
                <option value="">不复用（手动填写或使用已保存草稿）</option>
                {oauthAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    复用：{a.name} ({a.email})
                  </option>
                ))}
              </FieldSelect>
            </FormRow>
          )}
          <FormRow label="Client ID" required={!draft.reuse_account_id}>
            <FieldInput
              value={draft.client_id}
              onChange={(e) => setDraft({ ...draft, client_id: e.target.value })}
              placeholder={
                draft.reuse_account_id
                  ? '留空将自动复用上方所选账号的 Client ID'
                  : 'xxx.apps.googleusercontent.com'
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="Client Secret" required={!draft.reuse_account_id}>
            <SecretInput
              value={draft.client_secret}
              onChange={(v) => setDraft({ ...draft, client_secret: v })}
              placeholder={
                draft.reuse_account_id
                  ? '留空将自动复用上方所选账号的 Client Secret'
                  : 'GOCSPX-...'
              }
            />
          </FormRow>
          <FormRow
            label="Redirect URI"
            required
            tip="Web 客户端点当前域名；rclone 桌面端选 127.0.0.1 并手动换取"
          >
            <div className="flex flex-wrap gap-1.5">
              <FieldInput
                value={draft.redirect_uri}
                onChange={(e) => setDraft({ ...draft, redirect_uri: e.target.value })}
                className={`${inputCls} font-mono text-xs flex-1 min-w-[200px]`}
              />
              <button
                type="button"
                onClick={() =>
                  setDraft({
                    ...draft,
                    redirect_uri: `${window.location.origin}/api/oauth/callback`,
                  })
                }
                className={btnSecondaryCls}
              >
                当前域名
              </button>
              <button
                type="button"
                title="适合复用 rclone / 桌面应用类型 OAuth Client ID（Google 原生放行 127.0.0.1 任意端口，无需在控制台改 URI）"
                onClick={() =>
                  setDraft({
                    ...draft,
                    redirect_uri: 'http://127.0.0.1:53682/',
                  })
                }
                className={btnSecondaryCls}
              >
                桌面端 (127.0.0.1)
              </button>
              <CopyButton text={draft.redirect_uri} />
            </div>
          </FormRow>
          <FormRow
            label="授权范围"
            tip="按需组合权限：拉树选只读，加人/去重选读写，建号开 GCP 权限"
            group
          >
            <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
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
                    const active = addPerms.driveScope === opt.key;
                    return (
                      <button
                        key={opt.key}
                        type="button"
                        onClick={() => {
                          const next = { ...addPerms, driveScope: opt.key };
                          setAddPerms(next);
                          setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                        }}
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

              <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
                <div>
                  <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                    GCP 自动建 SA 权限{' '}
                    <code className="text-[11px] text-ink-muted">(cloud-platform)</code>
                  </div>
                  <div className="text-[11px] text-ink-muted">
                    自动创建 GCP 项目、批量签发与清理 Service Account 私钥
                  </div>
                </div>
                <Switch
                  checked={addPerms.gcpSaBuilder}
                  onChange={(v) => {
                    const next = { ...addPerms, gcpSaBuilder: v };
                    setAddPerms(next);
                    setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
                <div>
                  <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                    域名组织群组管理{' '}
                    <code className="text-[11px] text-ink-muted">(Cloud Identity / Directory)</code>
                  </div>
                  <div className="text-[11px] text-ink-muted">
                    仅 Cloud Identity / Workspace 域名管理员账号需要开启
                  </div>
                </div>
                <Switch
                  checked={addPerms.orgGroupAdmin}
                  onChange={(v) => {
                    const next = { ...addPerms, orgGroupAdmin: v };
                    setAddPerms(next);
                    setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                  }}
                />
              </div>

              {buildCustomOAuthScopes(addPerms).length === 0 && (
                <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
                  请至少选择一项授权权限后再点击生成授权链接。
                </div>
              )}
            </div>
          </FormRow>
          {(addPerms.gcpSaBuilder || addPerms.orgGroupAdmin) && (
            <GcpApiEnableCard
              mode="proactive"
              clientId={draft.client_id}
              highlightOrgGroup={draft.scope_mode === 'org_group_admin'}
            />
          )}
          <FormRow label="步骤 1" group>
            <button
              type="button"
              disabled={busy !== ''}
              onClick={handleOpenOAuth}
              className={btnPrimaryCls}
            >
              <ExternalLink className="h-3.5 w-3.5" /> 打开 Google 授权页
            </button>
          </FormRow>
          <FormRow
            label="步骤 2 (远程换取)"
            tip="远程部署无法回调 127.0.0.1 时，粘贴授权后完整 URL 换取"
          >
            <div className="flex gap-1.5">
              <FieldInput
                value={callbackUrlInput}
                onChange={(e) => setCallbackUrlInput(e.target.value)}
                placeholder="粘贴回调 URL (含 ?code=...) 或授权码"
                className={`${inputCls} font-mono text-xs flex-1`}
              />
              <button
                type="button"
                disabled={busy !== ''}
                onClick={handleExchangeCode}
                className={btnSecondaryCls}
              >
                换取 Token
              </button>
            </div>
          </FormRow>
        </div>
      )}

      {addTab === 'rclone' && (
        <div className="space-y-3">
          <FormRow
            label="配置内容"
            required
            tip="支持粘贴完整 rclone.conf，自动提取密钥、Token 与共享盘"
          >
            <FieldTextarea
              rows={6}
              value={rcloneConf}
              onChange={(e) => setRcloneConf(e.target.value)}
              placeholder={`[gd]\ntype = drive\nclient_id = ...\nclient_secret = ...\ntoken = {"refresh_token":"..."}\nteam_drive = 0A...`}
              className={`${textareaCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="导入选项" group>
            <div className="flex flex-wrap gap-6 pt-1">
              <Switch
                checked={rcloneReadonly}
                onChange={setRcloneReadonly}
                label="启用只读安全锁"
              />
              <Switch
                checked={rcloneAutoDrives}
                onChange={setRcloneAutoDrives}
                label="自动添加配置的 team_drive"
              />
            </div>
          </FormRow>
          <div className="flex justify-end pt-2">
            <button
              type="button"
              disabled={busy !== ''}
              onClick={handleImportRclone}
              className={btnPrimaryCls}
            >
              解析并导入
            </button>
          </div>
        </div>
      )}

      {addTab === 'manual' && (
        <div className="space-y-1">
          <FormRow label="备注名称" required>
            <FieldInput
              value={manualAcc.name}
              onChange={(e) => setManualAcc({ ...manualAcc, name: e.target.value })}
              className={inputCls}
            />
          </FormRow>
          <FormRow label="Client ID" required>
            <FieldInput
              value={manualAcc.client_id}
              onChange={(e) => setManualAcc({ ...manualAcc, client_id: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="Client Secret" required>
            <SecretInput
              value={manualAcc.client_secret}
              onChange={(v) => setManualAcc({ ...manualAcc, client_secret: v })}
            />
          </FormRow>
          <FormRow label="Refresh Token" required>
            <SecretInput
              value={manualAcc.refresh_token}
              onChange={(v) => setManualAcc({ ...manualAcc, refresh_token: v })}
            />
          </FormRow>
          <FormRow label="只读安全锁">
            <div className="pt-1">
              <Switch
                checked={manualAcc.read_only_lock}
                onChange={(v) => setManualAcc({ ...manualAcc, read_only_lock: v })}
              />
            </div>
          </FormRow>
          <div className="flex justify-end pt-3">
            <button
              type="button"
              disabled={busy !== ''}
              onClick={handleSaveManual}
              className={btnPrimaryCls}
            >
              保存账号
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
