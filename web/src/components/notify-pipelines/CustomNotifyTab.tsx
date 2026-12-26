import { FieldInput, FieldSelect, FieldTextarea, FormRow, Switch } from '../ui/FormControls';
import { Panel } from '../ui/Layout';
import { inputCls, selectCls, textareaCls } from '../ui/styles';
import { HeadersEditor } from '../editors/RuleEditors';
import type { CustomNotifyConfig } from './types';

export function CustomNotifyTab({
  value,
  fieldErrors = {},
  onChange,
}: {
  value: CustomNotifyConfig;
  fieldErrors?: Partial<Record<'url' | 'headers' | 'body_template', string>>;
  onChange: (next: CustomNotifyConfig) => void;
}) {
  return (
    <Panel title="自定义 HTTP 通知配置">
      <div className="max-w-2xl space-y-1">
        <FormRow label="启用">
          <div className="pt-1">
            <Switch checked={value.enabled} onChange={(v) => onChange({ ...value, enabled: v })} />
          </div>
        </FormRow>
        <FormRow label="名称">
          <FieldInput
            value={value.name}
            onChange={(e) => onChange({ ...value, name: e.target.value })}
            className={inputCls}
          />
        </FormRow>
        <FormRow label="请求方法">
          <FieldSelect
            value={value.method}
            onChange={(e) => onChange({ ...value, method: e.target.value })}
            className={`${selectCls} w-36`}
          >
            <option value="POST">POST</option>
            <option value="GET">GET</option>
          </FieldSelect>
        </FormRow>
        <FormRow label="请求 URL" required error={fieldErrors.url}>
          <FieldInput
            value={value.url}
            onChange={(e) => onChange({ ...value, url: e.target.value })}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="推送事件" group>
          <div className="flex flex-wrap gap-5 pt-1">
            <Switch
              checked={value.notify_realtime_strm !== false}
              onChange={(v) => onChange({ ...value, notify_realtime_strm: v })}
              label="增量变更"
            />
            <Switch
              checked={value.notify_sync_task !== false}
              onChange={(v) => onChange({ ...value, notify_sync_task: v })}
              label="全量任务"
            />
            <Switch
              checked={value.notify_circuit_breaker !== false}
              onChange={(v) => onChange({ ...value, notify_circuit_breaker: v })}
              label="异常告警"
            />
            <Switch
              checked={value.notify_emby_event !== false}
              onChange={(v) => onChange({ ...value, notify_emby_event: v })}
              label="Emby 入库"
            />
            <Switch
              checked={value.notify_system_health !== false}
              onChange={(v) => onChange({ ...value, notify_system_health: v })}
              label="系统健康告警"
            />
          </div>
        </FormRow>
        <FormRow
          label="请求头"
          tip="敏感请求头不回显，留空保留原值"
          extra="如 Authorization、Token、Key 等不会回显；删除整行可移除。"
          error={fieldErrors.headers}
          group
        >
          <HeadersEditor
            headers={value.headers}
            onChange={(headers) => onChange({ ...value, headers })}
          />
        </FormRow>
        {value.method !== 'GET' && (
          <FormRow
            label="Body 模板"
            tip="支持标题与正文占位符"
            extra="可用占位符：{{title}}、{{content}}。"
            error={fieldErrors.body_template}
          >
            <FieldTextarea
              rows={4}
              value={value.body_template}
              onChange={(e) => onChange({ ...value, body_template: e.target.value })}
              className={`${textareaCls} font-mono text-xs`}
            />
          </FormRow>
        )}
      </div>
    </Panel>
  );
}
