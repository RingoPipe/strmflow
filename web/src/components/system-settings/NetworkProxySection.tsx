import type { AppConfig } from '../../types/config';
import { FieldInput, FieldTextarea, FormRow, Switch } from '../ui/FormControls';
import { inputCls } from '../ui/styles';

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
  return (
    <div className="max-w-2xl space-y-1">
      <FormRow
        label="代理服务器"
        tip="仅用于 Google 与 Telegram 代理"
        extra="支持 http:// 与 socks5h://，密码不回显；未修改地址时自动保留，清空则移除代理。"
      >
        <FieldInput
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
      </FormRow>
      <FormRow label="Google API 速率 (QPS)">
        <FieldInput
          type="number"
          step="0.5"
          min={0.5}
          max={10}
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
      <FormRow label="分页请求延迟 (ms)">
        <FieldInput
          type="number"
          min={0}
          value={draft.google.list_delay_ms ?? 250}
          onChange={(e) =>
            onChange({
              ...draft,
              google: { ...draft.google, list_delay_ms: Number(e.target.value) || 0 },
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
          <FieldTextarea
            rows={3}
            value={allowlistText}
            onChange={(e) => onAllowlistTextChange(e.target.value)}
            placeholder={'127.0.0.1\n172.16.0.0/12\n192.168.1.0/24\nemby'}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
      )}
    </div>
  );
}
