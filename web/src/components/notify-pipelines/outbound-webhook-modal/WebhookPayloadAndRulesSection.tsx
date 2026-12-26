import type { OutboundWebhookConfig } from '../../../types/config';
import { HeadersEditor, PathRulesEditor, RegexRulesEditor } from '../../editors/RuleEditors';
import { FieldTextarea, FormRow } from '../../ui/FormControls';
import { compactTargetCls, textareaCls } from '../../ui/styles';
import { WEBHOOK_TEMPLATE_VARS, appendTemplateVar } from '../helpers';
import type { UpdateOutboundWebhook } from './types';

interface WebhookPayloadAndRulesSectionProps {
  item: OutboundWebhookConfig;
  fieldErrors?: Record<string, string>;
  onUpdateItem: UpdateOutboundWebhook;
}

export function WebhookPayloadAndRulesSection({
  item,
  fieldErrors = {},
  onUpdateItem,
}: WebhookPayloadAndRulesSectionProps) {
  return (
    <>
      {item.format === 'custom_template' && (
        <FormRow label="Body 模板" error={fieldErrors.custom_body_template}>
          <div className="space-y-1.5">
            <div role="group" aria-label="插入模板变量" className="flex flex-wrap gap-1">
              {WEBHOOK_TEMPLATE_VARS.map((v) => (
                <button
                  key={v}
                  type="button"
                  title={`插入变量 ${v}`}
                  onClick={() =>
                    onUpdateItem({
                      custom_body_template: appendTemplateVar(item.custom_body_template, v),
                    })
                  }
                  className={`${compactTargetCls} justify-center rounded bg-surface-subtle px-1.5 py-0.5 font-mono text-[10px] hover:bg-surface-badge`}
                >
                  {v}
                </button>
              ))}
            </div>
            <FieldTextarea
              rows={4}
              value={item.custom_body_template}
              onChange={(e) => onUpdateItem({ custom_body_template: e.target.value })}
              className={`${textareaCls} font-mono text-xs`}
            />
          </div>
        </FormRow>
      )}
      <FormRow
        label="自定义请求头"
        tip="敏感请求头不回显，留空保留原值"
        extra="如 Authorization、Token、Key 等不会回显，留空保存将保留原值。"
        error={fieldErrors.headers}
        group
      >
        <HeadersEditor
          headers={item.headers || {}}
          onChange={(headers) => onUpdateItem({ headers })}
        />
      </FormRow>
      <FormRow label="正则路径替换" group>
        <RegexRulesEditor
          rules={item.regex_mappings || []}
          onChange={(regex_mappings) => onUpdateItem({ regex_mappings })}
          showTester={false}
        />
      </FormRow>
      <FormRow label="前缀替换" group>
        <PathRulesEditor
          rules={item.path_mappings}
          onChange={(path_mappings) => onUpdateItem({ path_mappings })}
        />
      </FormRow>
    </>
  );
}
