import { ExternalLink } from 'lucide-react';
import type { GoogleAccount } from '../../../../types/accounts';
import type { OAuthAppDraft } from '../../../../types/config';
import { CopyButton } from '../../../ui/CopyButton';
import { FieldInput, FieldSelect, FormRow } from '../../../ui/FormControls';
import { SecretInput } from '../../../ui/SecretInput';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../../ui/styles';
import { GcpApiEnableCard } from '../../GcpApiEnableCard';
import type { OAuthPermSelection } from '../../oauthScopeHelpers';
import { DESKTOP_REDIRECT_URI } from './addAccountHelpers';
import { OAuthScopeSelector } from './OAuthScopeSelector';

interface OAuthTabPanelProps {
  oauthAccounts: GoogleAccount[];
  defaultOAuthRedirectUri?: string;
  draft: OAuthAppDraft;
  onDraftChange: (next: OAuthAppDraft) => void;
  perms: OAuthPermSelection;
  onPermsChange: (next: OAuthPermSelection) => void;
  callbackUrlInput: string;
  onCallbackUrlChange: (value: string) => void;
  fieldErrors?: Partial<
    Record<'client_id' | 'client_secret' | 'redirect_uri' | 'callbackUrlInput', string>
  >;
  isBusy: boolean;
  onOpenOAuth: () => void;
  onExchangeCode: () => void;
}

export function OAuthTabPanel({
  oauthAccounts,
  defaultOAuthRedirectUri,
  draft,
  onDraftChange,
  perms,
  onPermsChange,
  callbackUrlInput,
  onCallbackUrlChange,
  fieldErrors = {},
  isBusy,
  onOpenOAuth,
  onExchangeCode,
}: OAuthTabPanelProps) {
  return (
    <form
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
      }}
      className="space-y-1"
    >
      <FormRow label="账号备注">
        <FieldInput
          value={draft.account_remark}
          onChange={(e) => onDraftChange({ ...draft, account_remark: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      {oauthAccounts.length > 0 && (
        <FormRow
          label="复用已有应用凭证"
          tip="共用 OAuth 客户端时可复用已有密钥"
          extra="选择已有账号后，下方 Client ID 与 Secret 留空即自动复用。"
        >
          <FieldSelect
            value={draft.reuse_account_id || ''}
            onChange={(e) => onDraftChange({ ...draft, reuse_account_id: e.target.value })}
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
      <FormRow label="Client ID" required={!draft.reuse_account_id} error={fieldErrors.client_id}>
        <FieldInput
          value={draft.client_id}
          onChange={(e) => onDraftChange({ ...draft, client_id: e.target.value })}
          placeholder={
            draft.reuse_account_id
              ? '留空将自动复用上方所选账号的 Client ID'
              : 'xxx.apps.googleusercontent.com'
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="Client Secret"
        required={!draft.reuse_account_id}
        error={fieldErrors.client_secret}
      >
        <SecretInput
          value={draft.client_secret}
          onChange={(v) => onDraftChange({ ...draft, client_secret: v })}
          placeholder={
            draft.reuse_account_id ? '留空将自动复用上方所选账号的 Client Secret' : 'GOCSPX-...'
          }
        />
      </FormRow>
      <FormRow
        label="Redirect URI"
        required
        error={fieldErrors.redirect_uri}
        tip="Web 选当前域名，桌面端选本地回调"
        extra="Web 客户端点当前域名；rclone 桌面端选 127.0.0.1 后手动换取 Token。"
      >
        <div className="flex flex-wrap gap-1.5">
          <FieldInput
            value={draft.redirect_uri}
            onChange={(e) => onDraftChange({ ...draft, redirect_uri: e.target.value })}
            className={`${inputCls} font-mono text-xs flex-1 min-w-[200px]`}
          />
          {defaultOAuthRedirectUri?.trim() && (
            <button
              type="button"
              onClick={() =>
                onDraftChange({
                  ...draft,
                  redirect_uri: defaultOAuthRedirectUri.trim(),
                })
              }
              className={btnSecondaryCls}
            >
              全局默认
            </button>
          )}
          <button
            type="button"
            onClick={() =>
              onDraftChange({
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
            title="复用 rclone 或桌面端客户端"
            onClick={() =>
              onDraftChange({
                ...draft,
                redirect_uri: DESKTOP_REDIRECT_URI,
              })
            }
            className={btnSecondaryCls}
          >
            桌面端 (127.0.0.1)
          </button>
          <CopyButton text={draft.redirect_uri} />
        </div>
      </FormRow>
      <OAuthScopeSelector perms={perms} onChange={onPermsChange} />
      {(perms.gcpSaBuilder || perms.orgGroupAdmin) && (
        <GcpApiEnableCard
          mode="proactive"
          clientId={draft.client_id}
          highlightOrgGroup={draft.scope_mode === 'org_group_admin'}
        />
      )}
      <FormRow label="Google 授权" group>
        <button type="button" disabled={isBusy} onClick={onOpenOAuth} className={btnPrimaryCls}>
          <ExternalLink className="h-3.5 w-3.5" /> 打开 Google 授权页
        </button>
      </FormRow>
      <FormRow
        label="远程换取 Token"
        tip="远程部署时粘贴完整回调 URL 换取"
        error={fieldErrors.callbackUrlInput}
      >
        <div className="flex gap-1.5">
          <FieldInput
            value={callbackUrlInput}
            onChange={(e) => onCallbackUrlChange(e.target.value)}
            placeholder="粘贴回调 URL (含 ?code=...) 或授权码"
            className={`${inputCls} font-mono text-xs flex-1`}
          />
          <button
            type="button"
            disabled={isBusy}
            onClick={onExchangeCode}
            className={btnSecondaryCls}
          >
            换取 Token
          </button>
        </div>
      </FormRow>
    </form>
  );
}
