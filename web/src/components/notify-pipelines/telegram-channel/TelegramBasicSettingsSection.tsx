import { memo } from 'react';
import { FieldInput, FormRow, Switch } from '../../ui/FormControls';
import { Panel } from '../../ui/Layout';
import { SecretInput } from '../../ui/SecretInput';
import { inputCls } from '../../ui/styles';
import type { TelegramConfig } from '../types';

export interface TelegramBasicSettingsSectionProps {
  enabled: boolean;
  botToken: string;
  chatId: string;
  chatIdError?: string;
  userWhitelist: string;
  useGoogleProxy: boolean;
  notifyRealtimeStrm: boolean;
  notifySyncTask: boolean;
  notifyCircuitBreaker: boolean;
  notifyEmbyEvent: boolean;
  notifySystemHealth: boolean;
  filterWords: string;
  onPatch: (patch: Partial<TelegramConfig>) => void;
}

export const TelegramBasicSettingsSection = memo(function TelegramBasicSettingsSection({
  enabled,
  botToken,
  chatId,
  chatIdError,
  userWhitelist,
  useGoogleProxy,
  notifyRealtimeStrm,
  notifySyncTask,
  notifyCircuitBreaker,
  notifyEmbyEvent,
  notifySystemHealth,
  filterWords,
  onPatch,
}: TelegramBasicSettingsSectionProps) {
  return (
    <Panel title="Telegram 基础配置">
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用">
          <div className="pt-1">
            <Switch checked={enabled} onChange={(v) => onPatch({ enabled: v })} />
          </div>
        </FormRow>
        <FormRow label="Bot Token" tip="已保存的密钥不会回显，留空保存将保留原值">
          <SecretInput
            value={botToken}
            onChange={(v) => onPatch({ bot_token: v })}
            placeholder="留空保持不变"
          />
        </FormRow>
        <FormRow label="Chat ID" required error={chatIdError}>
          <FieldInput
            value={chatId}
            onChange={(e) => onPatch({ chat_id: e.target.value })}
            placeholder="-1001234567890"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="用户白名单 ID" tip="逗号分隔">
          <FieldInput
            value={userWhitelist}
            onChange={(e) => onPatch({ user_whitelist: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="使用系统代理">
          <div className="pt-1">
            <Switch checked={useGoogleProxy} onChange={(v) => onPatch({ use_google_proxy: v })} />
          </div>
        </FormRow>
        <FormRow label="推送事件" group>
          <div className="flex flex-wrap gap-5 pt-1">
            <Switch
              checked={notifyRealtimeStrm}
              onChange={(v) => onPatch({ notify_realtime_strm: v })}
              label="增量变更"
            />
            <Switch
              checked={notifySyncTask}
              onChange={(v) => onPatch({ notify_sync_task: v })}
              label="全量任务"
            />
            <Switch
              checked={notifyCircuitBreaker}
              onChange={(v) => onPatch({ notify_circuit_breaker: v })}
              label="异常与拦截告警"
            />
            <Switch
              checked={notifyEmbyEvent}
              onChange={(v) => onPatch({ notify_emby_event: v })}
              label="Emby 入库"
            />
            <Switch
              checked={notifySystemHealth}
              onChange={(v) => onPatch({ notify_system_health: v })}
              label="系统健康告警"
            />
          </div>
        </FormRow>
        <FormRow label="屏蔽词过滤" tip="分号或换行分隔，支持正则表达式">
          <FieldInput
            value={filterWords}
            onChange={(e) => onPatch({ filter_words: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
      </div>
    </Panel>
  );
});
