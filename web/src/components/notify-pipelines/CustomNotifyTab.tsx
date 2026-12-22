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
  fieldErrors?: Partial<Record<'url', string>>;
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
        <FormRow
          label="请求头"
          tip="敏感请求头不回显，留空保留原值"
          extra="如 Authorization、Token、Key 等不会回显；删除整行可移除。"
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
