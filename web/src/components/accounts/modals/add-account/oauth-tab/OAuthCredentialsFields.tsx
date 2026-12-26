import type { GoogleAccount } from '../../../../../types/accounts';
import type { OAuthAppDraft } from '../../../../../types/config';
import { FieldInput, FieldSelect, FormRow } from '../../../../ui/FormControls';
import { SecretInput } from '../../../../ui/SecretInput';
import { inputCls, selectCls } from '../../../../ui/styles';

interface OAuthCredentialsFieldsProps {
  oauthAccounts: GoogleAccount[];
  draft: OAuthAppDraft;
  onDraftChange: (next: OAuthAppDraft) => void;
  clientIdError?: string;
  clientSecretError?: string;
}

export function OAuthCredentialsFields({
  oauthAccounts,
  draft,
  onDraftChange,
  clientIdError,
  clientSecretError,
}: OAuthCredentialsFieldsProps) {
  return (
    <>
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
      <FormRow label="Client ID" required={!draft.reuse_account_id} error={clientIdError}>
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
      <FormRow label="Client Secret" required={!draft.reuse_account_id} error={clientSecretError}>
        <SecretInput
          value={draft.client_secret}
          onChange={(v) => onDraftChange({ ...draft, client_secret: v })}
          placeholder={
            draft.reuse_account_id ? '留空将自动复用上方所选账号的 Client Secret' : 'GOCSPX-...'
          }
        />
      </FormRow>
    </>
  );
}
