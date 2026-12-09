import { FieldInput, FormRow, Panel, SecretInput, Switch, inputCls } from '../UiPrimitives';
import type { TelegramConfig } from './types';

export function TelegramChannelTab({
  value,
  onChange,
}: {
  value: TelegramConfig;
  onChange: (next: TelegramConfig) => void;
}) {
  return (
    <Panel>
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用">
          <div className="pt-1">
            <Switch checked={value.enabled} onChange={(v) => onChange({ ...value, enabled: v })} />
          </div>
        </FormRow>
        <FormRow label="Bot Token" tip="已保存的密钥不会回显，留空保存将保留原值">
          <SecretInput
            value={value.bot_token}
            onChange={(v) => onChange({ ...value, bot_token: v })}
            placeholder="留空保持不变"
          />
        </FormRow>
        <FormRow label="Chat ID" required>
          <FieldInput
            value={value.chat_id}
            onChange={(e) => onChange({ ...value, chat_id: e.target.value })}
            placeholder="-1001234567890"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="用户白名单 ID" tip="逗号分隔">
          <FieldInput
            value={value.user_whitelist}
            onChange={(e) => onChange({ ...value, user_whitelist: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="使用系统代理">
          <div className="pt-1">
            <Switch
              checked={value.use_google_proxy}
              onChange={(v) => onChange({ ...value, use_google_proxy: v })}
            />
          </div>
        </FormRow>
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
              label="异常与拦截告警"
            />
            <Switch
              checked={value.notify_emby_event}
              onChange={(v) => onChange({ ...value, notify_emby_event: v })}
              label="Emby 入库"
            />
          </div>
        </FormRow>
        <FormRow label="屏蔽词过滤" tip="分号分隔，支持正则表达式">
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
