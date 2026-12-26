import { CopyButton } from '../../../../ui/CopyButton';
import { FieldInput, FormRow } from '../../../../ui/FormControls';
import { btnSecondaryCls, inputCls } from '../../../../ui/styles';
import { DESKTOP_REDIRECT_URI } from '../addAccountHelpers';

interface OAuthRedirectUriFieldProps {
  redirectUri: string;
  defaultOAuthRedirectUri?: string;
  error?: string;
  onChange: (nextRedirectUri: string) => void;
}

export function OAuthRedirectUriField({
  redirectUri,
  defaultOAuthRedirectUri,
  error,
  onChange,
}: OAuthRedirectUriFieldProps) {
  const trimmedDefault = defaultOAuthRedirectUri?.trim();

  return (
    <FormRow
      label="Redirect URI"
      required
      error={error}
      tip="Web 选当前域名，桌面端选本地回调"
      extra="Web 客户端点当前域名；rclone 桌面端选 127.0.0.1 后手动换取 Token。"
    >
      <div className="flex flex-wrap gap-1.5">
        <FieldInput
          value={redirectUri}
          onChange={(e) => onChange(e.target.value)}
          className={`${inputCls} font-mono text-xs flex-1 min-w-[200px]`}
        />
        {trimmedDefault && (
          <button
            type="button"
            onClick={() => onChange(trimmedDefault)}
            className={btnSecondaryCls}
          >
            全局默认
          </button>
        )}
        <button
          type="button"
          onClick={() => onChange(`${window.location.origin}/api/oauth/callback`)}
          className={btnSecondaryCls}
        >
          当前域名
        </button>
        <button
          type="button"
          title="复用 rclone 或桌面端客户端"
          onClick={() => onChange(DESKTOP_REDIRECT_URI)}
          className={btnSecondaryCls}
        >
          桌面端 (127.0.0.1)
        </button>
        <CopyButton text={redirectUri} />
      </div>
    </FormRow>
  );
}
