import type { AppConfig } from '../../types';
import {
  FieldInput,
  FormRow,
  SecretInput,
  Switch,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';

interface AuthSecuritySectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function AuthSecuritySection({ draft, onChange }: AuthSecuritySectionProps) {
  return (
    <div className="max-w-2xl space-y-1">
      <FormRow label="登录密码鉴权">
        <div className="pt-1">
          <Switch
            checked={draft.auth.enabled}
            onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, enabled: v } })}
          />
        </div>
      </FormRow>
      <FormRow label="管理员账号">
        <FieldInput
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
            onClick={() =>
              onChange({
                ...draft,
                auth: { ...draft.auth, api_token: crypto.randomUUID() },
              })
            }
            className={btnSecondaryCls}
          >
            重新生成
          </button>
        </div>
      </FormRow>
      <FormRow label="限制域名访问" tip="仅允许通过下方配置的公网域名访问面板">
        <div className="pt-1">
          <Switch
            checked={draft.server.restrict_to_domain ?? false}
            onChange={(v) =>
              onChange({
                ...draft,
                server: { ...draft.server, restrict_to_domain: v },
              })
            }
          />
        </div>
      </FormRow>
      <FormRow label="启用内置 SSL">
        <div className="pt-1">
          <Switch
            checked={draft.server.ssl_enabled ?? false}
            onChange={(v) => onChange({ ...draft, server: { ...draft.server, ssl_enabled: v } })}
          />
        </div>
      </FormRow>
      {draft.server.ssl_enabled && (
        <>
          <FormRow label="SSL 证书路径">
            <FieldInput
              value={draft.server.ssl_cert_path || ''}
              onChange={(e) =>
                onChange({
                  ...draft,
                  server: { ...draft.server, ssl_cert_path: e.target.value },
                })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="SSL 私钥路径">
            <FieldInput
              value={draft.server.ssl_key_path || ''}
              onChange={(e) =>
                onChange({
                  ...draft,
                  server: { ...draft.server, ssl_key_path: e.target.value },
                })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </>
      )}
    </div>
  );
}
