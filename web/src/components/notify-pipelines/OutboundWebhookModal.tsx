import { useState } from 'react';
import type { OutboundWebhookConfig, WebhookFormat } from '../../types';
import { integrationsApi } from '../../api/integrations';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import { getErrorMessage } from '../../utils/error';
import { FieldInput, FieldSelect, FieldTextarea, FormRow, Switch } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { SecretInput } from '../ui/SecretInput';
import {
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  compactTargetCls,
  inputCls,
  selectCls,
  textareaCls,
} from '../ui/styles';
import { HeadersEditor, PathRulesEditor, RegexRulesEditor } from '../editors/RuleEditors';
import {
  DEFAULT_WEBHOOK_TEST_ACTION,
  DEFAULT_WEBHOOK_TEST_PATH,
  WEBHOOK_TEMPLATE_VARS,
  appendTemplateVar,
  parseWebhookTimeoutSeconds,
} from './helpers';
import type { NotifyToastFn } from './types';

export function OutboundWebhookModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  fieldErrors = {},
  onChange,
  onSave,
  onClose,
  notify,
}: {
  open?: boolean;
  editing: ConfigArrayModalState<OutboundWebhookConfig>;
  dirty?: boolean;
  saving?: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: ConfigArrayModalState<OutboundWebhookConfig>) => void;
  onSave: () => void;
  onClose: () => void;
  notify: NotifyToastFn;
}) {
  const [testPath, setTestPath] = useState(DEFAULT_WEBHOOK_TEST_PATH);
  const [testAction, setTestAction] = useState(DEFAULT_WEBHOOK_TEST_ACTION);

  const isEditing = editing.idx >= 0;
  const updateItem = (patch: Partial<OutboundWebhookConfig>) =>
    onChange({ ...editing, item: { ...editing.item, ...patch } });

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑下游 Webhook' : '添加下游 Webhook'}
      widthCls="max-w-2xl"
      dirty={dirty}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={saving}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button type="button" disabled={saving} onClick={onSave} className={btnPrimaryCls}>
            {saving ? '保存中...' : '保存'}
          </button>
        </>
      )}
    >
      <FormRow label="名称" required error={fieldErrors.name}>
        <FieldInput
          value={editing.item.name}
          onChange={(e) => updateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="接收 URL" required error={fieldErrors.url}>
        <FieldInput
          value={editing.item.url}
          onChange={(e) => updateItem({ url: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="报文格式">
        <FieldSelect
          value={editing.item.format}
          onChange={(e) => updateItem({ format: e.target.value as WebhookFormat })}
          className={selectCls}
        >
          <option value="native_json">标准批量 JSON (HMAC 签名)</option>
          <option value="clouddrive2_compat">CloudDrive2 0.9.8 兼容格式</option>
          <option value="custom_template">自定义 Body 模板</option>
        </FieldSelect>
      </FormRow>
      <FormRow
        label="签名密钥"
        tip={
          isEditing
            ? '已保存的密钥不会回显，留空保存将保留原值；如需关闭 HMAC 签名请点击右侧清除按钮'
            : '可选，填写后发送请求将附带 HMAC 签名'
        }
      >
        <div className="flex items-center gap-1.5">
          <div className="flex-1">
            <SecretInput
              value={editing.item.secret}
              onChange={(v) => updateItem({ secret: v, clear_secret: false })}
              placeholder={
                editing.item.clear_secret
                  ? '保存后将清除密钥并关闭 HMAC 签名'
                  : isEditing
                    ? '留空保持不变'
                    : '可选，用于 HMAC 签名'
              }
            />
          </div>
          {isEditing && (
            <button
              type="button"
              onClick={() =>
                updateItem({
                  secret: '',
                  clear_secret: !editing.item.clear_secret,
                })
              }
              className={`${
                editing.item.clear_secret ? btnDangerCls : btnSecondaryCls
              } whitespace-nowrap`}
            >
              {editing.item.clear_secret ? '取消清除' : '清除密钥'}
            </button>
          )}
        </div>
      </FormRow>
      <FormRow label="超时 (秒)">
        <FieldInput
          type="number"
          value={editing.item.timeout_seconds}
          onChange={(e) =>
            updateItem({ timeout_seconds: parseWebhookTimeoutSeconds(e.target.value) })
          }
          className={`${inputCls} font-mono text-xs w-32`}
        />
      </FormRow>
      <FormRow label="行为选项" group>
        <div className="flex flex-wrap gap-5 pt-1">
          <Switch
            checked={editing.item.notify_unmatched}
            onChange={(v) => updateItem({ notify_unmatched: v })}
            label="未匹配规则仍发送"
          />
          <Switch
            checked={editing.item.expand_folder_delete}
            onChange={(v) => updateItem({ expand_folder_delete: v })}
            label="目录删除展开为单文件"
          />
        </div>
      </FormRow>
      {editing.item.format === 'custom_template' && (
        <FormRow label="Body 模板">
          <div className="space-y-1.5">
            <div className="flex flex-wrap gap-1">
              {WEBHOOK_TEMPLATE_VARS.map((v) => (
                <button
                  key={v}
                  type="button"
                  onClick={() =>
                    updateItem({
                      custom_body_template: appendTemplateVar(editing.item.custom_body_template, v),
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
              value={editing.item.custom_body_template}
              onChange={(e) => updateItem({ custom_body_template: e.target.value })}
              className={`${textareaCls} font-mono text-xs`}
            />
          </div>
        </FormRow>
      )}
      <FormRow
        label="自定义请求头"
        tip="敏感请求头不回显，留空保留原值"
        extra="如 Authorization、Token、Key 等不会回显，留空保存将保留原值。"
        group
      >
        <HeadersEditor
          headers={editing.item.headers || {}}
          onChange={(headers) => updateItem({ headers })}
        />
      </FormRow>
      <FormRow label="正则路径替换" group>
        <RegexRulesEditor
          rules={editing.item.regex_mappings || []}
          onChange={(regex_mappings) => updateItem({ regex_mappings })}
          showTester={false}
        />
      </FormRow>
      <FormRow label="前缀替换" group>
        <PathRulesEditor
          rules={editing.item.path_mappings}
          onChange={(path_mappings) => updateItem({ path_mappings })}
        />
      </FormRow>
      <FormRow label="模拟推送测试" group>
        <div className="flex gap-1.5">
          <select
            aria-label="模拟测试事件动作"
            value={testAction}
            onChange={(e) => setTestAction(e.target.value)}
            className={`${selectCls} w-28`}
          >
            <option value="create">create</option>
            <option value="delete">delete</option>
          </select>
          <input
            aria-label="模拟测试文件路径"
            value={testPath}
            onChange={(e) => setTestPath(e.target.value)}
            className={`${inputCls} font-mono text-xs flex-1`}
          />
          <button
            type="button"
            onClick={async () => {
              try {
                const res = await integrationsApi.testOutboundWebhook(
                  editing.item,
                  testPath,
                  testAction
                );
                notify('success', res.results.join(' | '));
              } catch (e: unknown) {
                notify('error', getErrorMessage(e));
              }
            }}
            className={btnSecondaryCls}
          >
            发送
          </button>
        </div>
      </FormRow>
    </Modal>
  );
}
