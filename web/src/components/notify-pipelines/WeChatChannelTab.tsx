import {
  FieldInput,
  FieldSelect,
  FormRow,
  Panel,
  SecretInput,
  Switch,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import type { WeChatConfig } from './types';

export function WeChatChannelTab({
  value,
  onChange,
}: {
  value: WeChatConfig;
  onChange: (next: WeChatConfig) => void;
}) {
  return (
    <Panel>
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用">
          <div className="pt-1">
            <Switch checked={value.enabled} onChange={(v) => onChange({ ...value, enabled: v })} />
          </div>
        </FormRow>
        <FormRow label="接入模式">
          <FieldSelect
            value={value.mode}
            onChange={(e) => onChange({ ...value, mode: e.target.value })}
            className={selectCls}
          >
            <option value="app">自建应用 (CorpID + Secret + AgentId)</option>
            <option value="webhook_bot">群机器人 (Webhook Key)</option>
          </FieldSelect>
        </FormRow>
        {value.mode !== 'webhook_bot' ? (
          <>
            <FormRow label="CorpID" required>
              <FieldInput
                value={value.corpid}
                onChange={(e) => onChange({ ...value, corpid: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="AppSecret" tip="已保存的密钥不会回显，留空保存将保留原值">
              <SecretInput
                value={value.appsecret}
                onChange={(v) => onChange({ ...value, appsecret: v })}
                placeholder="留空保持不变"
              />
            </FormRow>
            <FormRow label="AgentId" required>
              <FieldInput
                value={value.agentid}
                onChange={(e) => onChange({ ...value, agentid: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="接收成员">
              <FieldInput
                value={value.touser}
                onChange={(e) => onChange({ ...value, touser: e.target.value })}
                placeholder="@all"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="API 代理地址">
              <FieldInput
                value={value.proxy_url}
                onChange={(e) => onChange({ ...value, proxy_url: e.target.value })}
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </>
        ) : (
          <FormRow label="Webhook Key" tip="已保存的密钥不会回显，留空保存将保留原值">
            <SecretInput
              value={value.bot_webhook_key}
              onChange={(v) => onChange({ ...value, bot_webhook_key: v })}
              placeholder="留空保持不变"
            />
          </FormRow>
        )}
        <FormRow label="推送事件" group>
          <div className="flex flex-wrap gap-5 pt-1">
            <Switch
              checked={value.notify_realtime_strm}
              onChange={(v) => onChange({ ...value, notify_realtime_strm: v })}
              label="增量变更"
            />
            <Switch
              checked={value.notify_sync_task}
              onChange={(v) => onChange({ ...value, notify_sync_task: v })}
              label="全量任务"
            />
            <Switch
              checked={value.notify_circuit_breaker}
              onChange={(v) => onChange({ ...value, notify_circuit_breaker: v })}
              label="异常告警"
            />
            <Switch
              checked={value.notify_emby_event}
              onChange={(v) => onChange({ ...value, notify_emby_event: v })}
              label="Emby 入库"
            />
          </div>
        </FormRow>
        <FormRow label="屏蔽词过滤">
          <FieldInput
            value={value.filter_words}
            onChange={(e) => onChange({ ...value, filter_words: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
      </div>
    </Panel>
  );
}
