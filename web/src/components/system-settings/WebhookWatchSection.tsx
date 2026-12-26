import { useId } from 'react';
import type { AppConfig } from '../../types/config';
import { AlertBanner } from '../ui/AlertBanner';
import { CopyButton } from '../ui/CopyButton';
import { FieldInput, FormRow } from '../ui/FormControls';
import { SecretInput } from '../ui/SecretInput';
import { btnSecondaryCls, inputCls } from '../ui/styles';
import {
  buildGdWebhookCallbackUrl,
  buildStandardOAuthRedirectUri,
  isSafeHttpUrl,
  isValidWebhookPath,
} from './systemSettingsHelpers';

interface WebhookWatchSectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function WebhookWatchSection({ draft, onChange }: WebhookWatchSectionProps) {
  const publicUrlHintId = useId();
  const oauthErrorId = useId();
  const gdCallback = buildGdWebhookCallbackUrl(
    draft.server.public_url,
    draft.server.gd_webhook_path
  );
  const standardOAuthCallback = buildStandardOAuthRedirectUri(
    draft.server.public_url,
    typeof window !== 'undefined' ? window.location.origin : undefined
  );
  const trimmedPublicUrl = draft.server.public_url?.trim() || '';
  const hasMalformedPublicUrl = trimmedPublicUrl.length > 0 && !isSafeHttpUrl(trimmedPublicUrl);
  const showPublicUrlWarning =
    trimmedPublicUrl.length > 0 &&
    (!trimmedPublicUrl.startsWith('https://') || hasMalformedPublicUrl);
  const webhookPathError = !isValidWebhookPath(draft.server.gd_webhook_path)
    ? '接收路径必须以 / 开头且不能包含空白或路径穿越段'
    : undefined;
  const trimmedOAuthUri = draft.server.oauth_redirect_uri?.trim() || '';
  const showOAuthUriWarning = trimmedOAuthUri.length > 0 && !isSafeHttpUrl(trimmedOAuthUri);
  const debounceError =
    !Number.isFinite(draft.server.debounce_seconds) ||
    draft.server.debounce_seconds < 0 ||
    draft.server.debounce_seconds > 86400
      ? '聚批防抖窗口需在 0–86400 秒之间'
      : undefined;
  const rcloneWait = draft.server.rclone_wait_seconds ?? 5;
  const rcloneWaitError =
    !Number.isFinite(rcloneWait) || rcloneWait < 0 || rcloneWait > 3600
      ? 'Rclone 刷新后等待需在 0–3600 秒之间'
      : undefined;
  const pollError =
    !Number.isFinite(draft.server.fallback_poll_minutes) ||
    draft.server.fallback_poll_minutes < 0 ||
    draft.server.fallback_poll_minutes > 43200
      ? '定时轮询间隔需在 0–43200 分钟之间'
      : undefined;

  return (
    <div className="max-w-2xl space-y-1">
      <FormRow label="公网 HTTPS 域名" tip="向 Google 注册实时 Watch 通道必填">
        <div className="space-y-2">
          <FieldInput
            spellCheck={false}
            aria-invalid={hasMalformedPublicUrl || undefined}
            aria-errormessage={hasMalformedPublicUrl ? publicUrlHintId : undefined}
            aria-describedby={showPublicUrlWarning ? publicUrlHintId : undefined}
            value={draft.server.public_url}
            onChange={(e) =>
              onChange({
                ...draft,
                server: { ...draft.server, public_url: e.target.value },
              })
            }
            placeholder="https://strm.example.com"
            className={`${inputCls} font-mono text-xs`}
          />
          {showPublicUrlWarning && (
            <div id={publicUrlHintId} role={hasMalformedPublicUrl ? 'alert' : 'status'}>
              <AlertBanner variant="warning" live="off" compact>
                Google Push Watch 仅支持有效的 https:// 公网域名；非 HTTPS 地址保存后将自动停止实时
                Watch 通道。
              </AlertBanner>
            </div>
          )}
        </div>
      </FormRow>
      <FormRow label="接收路径" error={webhookPathError}>
        <FieldInput
          spellCheck={false}
          value={draft.server.gd_webhook_path}
          onChange={(e) =>
            onChange({
              ...draft,
              server: { ...draft.server, gd_webhook_path: e.target.value },
            })
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="校验密钥">
        <SecretInput
          value={draft.server.gd_webhook_secret}
          onChange={(v) =>
            onChange({
              ...draft,
              server: { ...draft.server, gd_webhook_secret: v },
            })
          }
          placeholder="留空保持不变"
        />
      </FormRow>
      <FormRow
        label="完整回调 URL"
        extra="修改公网域名、接收路径或校验密钥并保存后，系统会自动在后台重新注册已启用的 Watch 通道（清空或改为非 HTTPS 时自动停止），并短暂兼容旧路径与密钥以平滑过渡。"
      >
        <div className="flex gap-1.5">
          <FieldInput
            readOnly
            value={gdCallback}
            className={`${inputCls} font-mono text-xs bg-surface-subtle dark:bg-surface-canvas flex-1`}
          />
          <CopyButton text={gdCallback} />
        </div>
      </FormRow>
      <FormRow
        label="默认 OAuth 回调地址"
        tip="新增 OAuth 账号与原位重新授权默认继承该地址"
        extra="留空自动跟随当前访问域名 + /api/oauth/callback；支持自定义同域名路径（如 /api/auth/callback），后端会自动接管免 404，单个账号弹窗内仍可临时覆盖。"
      >
        <div className="space-y-1.5">
          <FieldInput
            spellCheck={false}
            aria-invalid={showOAuthUriWarning || undefined}
            aria-errormessage={showOAuthUriWarning ? oauthErrorId : undefined}
            aria-describedby={showOAuthUriWarning ? oauthErrorId : undefined}
            value={draft.server.oauth_redirect_uri || ''}
            onChange={(e) =>
              onChange({
                ...draft,
                server: { ...draft.server, oauth_redirect_uri: e.target.value },
              })
            }
            placeholder={standardOAuthCallback}
            className={`${inputCls} font-mono text-xs`}
          />
          {showOAuthUriWarning && (
            <div id={oauthErrorId} role="alert">
              <AlertBanner variant="warning" live="off" compact>
                OAuth 回调地址必须是有效的 http:// 或 https:// URL。
              </AlertBanner>
            </div>
          )}
          <div className="flex flex-wrap gap-1.5">
            <button
              type="button"
              onClick={() =>
                onChange({
                  ...draft,
                  server: { ...draft.server, oauth_redirect_uri: standardOAuthCallback },
                })
              }
              className={btnSecondaryCls}
            >
              标准路径
            </button>
            <button
              type="button"
              onClick={() =>
                onChange({
                  ...draft,
                  server: { ...draft.server, oauth_redirect_uri: 'http://127.0.0.1' },
                })
              }
              className={btnSecondaryCls}
            >
              127.0.0.1 本地
            </button>
            <button
              type="button"
              onClick={() =>
                onChange({
                  ...draft,
                  server: { ...draft.server, oauth_redirect_uri: '' },
                })
              }
              className={btnSecondaryCls}
            >
              恢复自动
            </button>
          </div>
        </div>
      </FormRow>
      <FormRow label="聚批防抖窗口 (秒)" error={debounceError}>
        <FieldInput
          type="number"
          min={0}
          max={86400}
          value={draft.server.debounce_seconds}
          onChange={(e) =>
            onChange({
              ...draft,
              server: {
                ...draft.server,
                debounce_seconds: Math.max(0, Number(e.target.value) || 5),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="Rclone 刷新后等待 (秒)" error={rcloneWaitError}>
        <FieldInput
          type="number"
          min={0}
          max={3600}
          value={rcloneWait}
          onChange={(e) =>
            onChange({
              ...draft,
              server: {
                ...draft.server,
                rclone_wait_seconds: Math.max(0, Number(e.target.value) || 0),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="定时轮询间隔 (分钟)" error={pollError}>
        <FieldInput
          type="number"
          min={0}
          max={43200}
          value={draft.server.fallback_poll_minutes}
          onChange={(e) =>
            onChange({
              ...draft,
              server: {
                ...draft.server,
                fallback_poll_minutes: Math.max(0, Number(e.target.value) || 15),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
    </div>
  );
}
