import { useId } from 'react';
import type { AppConfig } from '../../types/config';
import { AlertBanner } from '../ui/AlertBanner';
import { FieldInput, FieldTextarea, FormRow, Switch } from '../ui/FormControls';
import { inputCls } from '../ui/styles';
import { findOverlyBroadAllowlistEntries, isValidProxyUrl } from './systemSettingsHelpers';

interface NetworkProxySectionProps {
  draft: AppConfig;
  allowlistText: string;
  onAllowlistTextChange: (raw: string) => void;
  onChange: (next: AppConfig) => void;
}

export function NetworkProxySection({
  draft,
  allowlistText,
  onAllowlistTextChange,
  onChange,
}: NetworkProxySectionProps) {
  const proxyErrorId = useId();
  const allowlistWarningId = useId();
  const hasInvalidProxy = !isValidProxyUrl(draft.google.proxy_url);
  const qpsOutOfRange =
    !Number.isFinite(draft.google.qps_limit) ||
    draft.google.qps_limit < 0.1 ||
    draft.google.qps_limit > 1000;
  const delayValue = draft.google.list_delay_ms ?? 250;
  const delayOutOfRange = !Number.isFinite(delayValue) || delayValue < 0 || delayValue > 60000;
  const broadAllowlistEntries = draft.server.block_private_outbound
    ? findOverlyBroadAllowlistEntries(draft.server.outbound_allowlist)
    : [];

  return (
    <div className="max-w-2xl space-y-1">
      <FormRow
        label="代理服务器"
        tip="仅用于 Google 与 Telegram 代理"
        extra="支持 http:// 与 socks5h://，密码不回显；未修改地址时自动保留，清空则移除代理。"
      >
        <div className="space-y-2">
          <FieldInput
            autoComplete="off"
            spellCheck={false}
            aria-invalid={hasInvalidProxy || undefined}
            aria-errormessage={hasInvalidProxy ? proxyErrorId : undefined}
            aria-describedby={hasInvalidProxy ? proxyErrorId : undefined}
            value={draft.google.proxy_url}
            onChange={(e) =>
              onChange({
                ...draft,
                google: { ...draft.google, proxy_url: e.target.value },
              })
            }
            placeholder="http://127.0.0.1:7890"
            className={`${inputCls} font-mono text-xs`}
          />
          {hasInvalidProxy && (
            <div id={proxyErrorId} role="alert">
              <AlertBanner variant="warning" live="off" compact>
                代理地址格式无效，请使用 http://、https://、socks5:// 或 socks5h://
                开头并包含主机名。
              </AlertBanner>
            </div>
          )}
        </div>
      </FormRow>
      <FormRow
        label="Google API 速率 (QPS)"
        error={qpsOutOfRange ? 'Google API 速率 (QPS) 需在 0.1–1000 之间' : undefined}
      >
        <FieldInput
          type="number"
          step="0.1"
          min={0.1}
          max={1000}
          value={draft.google.qps_limit}
          onChange={(e) =>
            onChange({
              ...draft,
              google: { ...draft.google, qps_limit: Number(e.target.value) || 4 },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow
        label="分页请求延迟 (ms)"
        error={delayOutOfRange ? '分页请求延迟需在 0–60000 ms 之间' : undefined}
      >
        <FieldInput
          type="number"
          min={0}
          max={60000}
          value={delayValue}
          onChange={(e) =>
            onChange({
              ...draft,
              google: {
                ...draft.google,
                list_delay_ms: Math.max(0, Number(e.target.value) || 0),
              },
            })
          }
          className={`${inputCls} font-mono text-xs w-40`}
        />
      </FormRow>
      <FormRow label="个人云端硬盘名称">
        <FieldInput
          value={draft.google.personal_drive_alias}
          onChange={(e) =>
            onChange({
              ...draft,
              google: { ...draft.google, personal_drive_alias: e.target.value },
            })
          }
          className={inputCls}
        />
      </FormRow>
      <FormRow
        label="严格出站防 SSRF"
        tip="开启后额外拦截内网、Docker 与回环"
        extra="云元数据、链路本地与非 HTTP(S) 始终拦截；严格模式下需配合下方白名单放行内网。"
      >
        <div className="pt-1">
          <Switch
            checked={Boolean(draft.server.block_private_outbound)}
            onChange={(v) =>
              onChange({
                ...draft,
                server: { ...draft.server, block_private_outbound: v },
              })
            }
            label="开启严格模式（默认关闭以兼容自托管内网/Docker/回环）"
          />
        </div>
      </FormRow>
      {draft.server.block_private_outbound && (
        <FormRow
          label="出站内网白名单"
          tip="严格模式下放行的内网地址"
          extra="支持 IP、CIDR 或主机名，每行一条或逗号分隔，也支持环境变量 STRMFLOW_OUTBOUND_ALLOWLIST。"
        >
          <div className="space-y-2">
            <FieldTextarea
              rows={3}
              spellCheck={false}
              aria-describedby={broadAllowlistEntries.length > 0 ? allowlistWarningId : undefined}
              value={allowlistText}
              onChange={(e) => onAllowlistTextChange(e.target.value)}
              placeholder={'127.0.0.1\n172.16.0.0/12\n192.168.1.0/24\nemby'}
              className={`${inputCls} font-mono text-xs`}
            />
            {broadAllowlistEntries.length > 0 && (
              <div id={allowlistWarningId} role="status" aria-live="polite">
                <AlertBanner variant="warning" live="off" compact>
                  检测到宽泛白名单条目（{broadAllowlistEntries.join('、')}），可能会绕过严格 SSRF
                  防护，请缩小为具体 IP、CIDR 或主机名。
                </AlertBanner>
              </div>
            )}
          </div>
        </FormRow>
      )}
    </div>
  );
}
