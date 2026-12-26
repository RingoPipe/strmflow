import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { Panel } from '../../ui/Layout';
import { SecretInput } from '../../ui/SecretInput';
import { inputCls, selectCls } from '../../ui/styles';
import type { WeChatConfig } from '../types';

export interface WeChatBasicSettingsSectionProps {
  value: WeChatConfig;
  fieldErrors: Partial<Record<'corpid' | 'agentid' | 'proxy_url', string>>;
  onPatch: (patch: Partial<WeChatConfig>) => void;
}

export function WeChatBasicSettingsSection({
  value,
  fieldErrors,
  onPatch,
}: WeChatBasicSettingsSectionProps) {
  return (
    <Panel title="企业微信基础配置">
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用">
          <div className="pt-1">
            <Switch checked={value.enabled} onChange={(v) => onPatch({ enabled: v })} />
          </div>
        </FormRow>
        <FormRow label="接入模式">
          <FieldSelect
            value={value.mode}
            onChange={(e) => onPatch({ mode: e.target.value })}
            className={selectCls}
          >
            <option value="app">自建应用 (CorpID + Secret + AgentId)</option>
            <option value="webhook_bot">群机器人 (Webhook Key)</option>
          </FieldSelect>
        </FormRow>
        {value.mode !== 'webhook_bot' ? (
          <>
            <FormRow label="CorpID" required error={fieldErrors.corpid}>
              <FieldInput
                value={value.corpid}
                onChange={(e) => onPatch({ corpid: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="AppSecret" tip="已保存的密钥不会回显，留空保存将保留原值">
              <SecretInput
                value={value.appsecret}
                onChange={(v) => onPatch({ appsecret: v })}
                placeholder="留空保持不变"
              />
            </FormRow>
            <FormRow label="AgentId" required error={fieldErrors.agentid}>
              <FieldInput
                value={value.agentid}
                onChange={(e) => onPatch({ agentid: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="接收成员">
              <FieldInput
                value={value.touser}
                onChange={(e) => onPatch({ touser: e.target.value })}
                placeholder="@all"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="API 代理地址" error={fieldErrors.proxy_url}>
              <FieldInput
                value={value.proxy_url}
                onChange={(e) => onPatch({ proxy_url: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </>
        ) : (
          <FormRow label="Webhook Key" tip="已保存的密钥不会回显，留空保存将保留原值">
            <SecretInput
              value={value.bot_webhook_key}
              onChange={(v) => onPatch({ bot_webhook_key: v })}
              placeholder="留空保持不变"
            />
          </FormRow>
        )}
        {value.mode === 'webhook_bot' && (
          <FormRow
            label="API 代理地址"
            tip="留空则直连企业微信官方接口"
            error={fieldErrors.proxy_url}
          >
            <FieldInput
              value={value.proxy_url}
              onChange={(e) => onPatch({ proxy_url: e.target.value })}
              placeholder="https://qyapi.weixin.qq.com"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        )}
        <FormRow label="推送事件" group>
          <div className="flex flex-wrap gap-5 pt-1">
            <Switch
              checked={value.notify_realtime_strm}
              onChange={(v) => onPatch({ notify_realtime_strm: v })}
              label="增量变更"
            />
            <Switch
              checked={value.notify_sync_task}
              onChange={(v) => onPatch({ notify_sync_task: v })}
              label="全量任务"
            />
            <Switch
              checked={value.notify_circuit_breaker}
              onChange={(v) => onPatch({ notify_circuit_breaker: v })}
              label="异常告警"
            />
            <Switch
              checked={value.notify_emby_event}
              onChange={(v) => onPatch({ notify_emby_event: v })}
              label="Emby 入库"
            />
            <Switch
              checked={value.notify_system_health !== false}
              onChange={(v) => onPatch({ notify_system_health: v })}
              label="系统健康告警"
            />
          </div>
        </FormRow>
        <FormRow label="屏蔽词过滤">
          <FieldInput
            value={value.filter_words}
            onChange={(e) => onPatch({ filter_words: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
      </div>
    </Panel>
  );
}
