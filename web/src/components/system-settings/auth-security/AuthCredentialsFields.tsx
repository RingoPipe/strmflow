import { notify } from '../../../stores/toastStore';
import type { AppConfig } from '../../../types/config';
import { getErrorMessage } from '../../../utils/error';
import { AlertBanner } from '../../ui/AlertBanner';
import { FieldInput, FormRow, Switch } from '../../ui/FormControls';
import { SecretInput } from '../../ui/SecretInput';
import { btnSecondaryCls, inputCls } from '../../ui/styles';
import { generateSecureToken, sanitizeErrorMessage } from '../systemSettingsHelpers';

interface AuthCredentialsFieldsProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function AuthCredentialsFields({ draft, onChange }: AuthCredentialsFieldsProps) {
  const showDomainLockoutWarning =
    Boolean(draft.server.restrict_to_domain) && !draft.server.public_url?.trim();
  const usernameError = !draft.auth.username.trim() ? '管理员账号不能为空' : undefined;

  return (
    <>
      <FormRow label="登录密码鉴权">
        <div className="pt-1">
          <Switch
            checked={draft.auth.enabled}
            onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, enabled: v } })}
          />
        </div>
      </FormRow>
      <FormRow label="管理员账号" error={usernameError}>
        <FieldInput
          required
          aria-required="true"
          autoComplete="username"
          value={draft.auth.username}
          onChange={(e) =>
            onChange({ ...draft, auth: { ...draft.auth, username: e.target.value } })
          }
          className={inputCls}
        />
      </FormRow>
      <FormRow label="管理员密码">
        <SecretInput
          value={draft.auth.password}
          onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, password: v } })}
          placeholder="留空保持不变"
        />
      </FormRow>
      <FormRow label="API Bearer Token">
        <div className="flex gap-1.5">
          <div className="flex-1">
            <SecretInput
              value={draft.auth.api_token}
              onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, api_token: v } })}
              placeholder="留空保持不变"
            />
          </div>
          <button
            type="button"
            onClick={() => {
              try {
                onChange({
                  ...draft,
                  auth: { ...draft.auth, api_token: generateSecureToken() },
                });
              } catch (err: unknown) {
                notify('error', sanitizeErrorMessage(getErrorMessage(err)));
              }
            }}
            className={btnSecondaryCls}
          >
            重新生成
          </button>
        </div>
      </FormRow>
      <FormRow label="限制域名访问" tip="仅允许通过下方配置的公网域名访问面板">
        <div className="space-y-2 pt-1">
          <Switch
            checked={draft.server.restrict_to_domain ?? false}
            onChange={(v) =>
              onChange({
                ...draft,
                server: { ...draft.server, restrict_to_domain: v },
              })
            }
          />
          {showDomainLockoutWarning && (
            <AlertBanner variant="warning" compact>
              尚未配置「公网 HTTPS 域名」，开启限制域名访问可能导致无法通过当前地址登录面板。
            </AlertBanner>
          )}
        </div>
      </FormRow>
    </>
  );
}
