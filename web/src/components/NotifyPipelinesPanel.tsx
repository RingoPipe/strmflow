import { useState } from 'react';
import { Plus, Save, Send, Trash2 } from 'lucide-react';
import type { AppConfig, OutboundWebhookConfig, WebhookFormat } from '../types';
import { api } from '../api';
import { useConfigArrayModal } from '../hooks/useConfigArrayModal';
import { useConfigDraft } from '../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../hooks/useUnsavedChangesGuard';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import {
  FieldInput,
  FieldSelect,
  FieldTextarea,
  FormRow,
  Modal,
  Panel,
  SecretInput,
  Switch,
  UnderlineTabs,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  tableTdCls,
  tableThCls,
  textareaCls,
} from './UiPrimitives';
import { HeadersEditor, PathRulesEditor, RegexRulesEditor } from './editors/RuleEditors';
import { getErrorMessage } from '../utils/error';

const VARS = [
  '{{ACTION}}',
  '{{FILE_PATH}}',
  '{{SOURCE_PATH}}',
  '{{IS_DIR}}',
  '{{MEDIA_KIND}}',
  '{{FILE_SIZE}}',
  '{{TASK_NAME}}',
  '{{DRIVE_ID}}',
  '{{TIMESTAMP}}',
];

export function NotifyPipelinesPanel({
  config,
  onSaveConfig,
  notify,
}: {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [tab, setTab] = useState<'telegram' | 'wechat' | 'custom' | 'webhook'>('telegram');
  const { draft, setDraft, isDirty, reset, runSave } = useConfigDraft(config);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState('');

  useUnsavedChangesGuard(isDirty, { label: '消息与 Webhook' });

  const {
    editing: editWh,
    setEditing: setEditWh,
    save: saveWebhookModal,
  } = useConfigArrayModal<OutboundWebhookConfig>({
    items: draft.outbound_webhooks,
    onSaveList: (list) => runSave(() => onSaveConfig({ ...draft, outbound_webhooks: list })),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '下游 Webhook 已保存',
  });
  const [testPath, setTestPath] = useState('/my-drive/动漫/S01E01.strm');
  const [testAction, setTestAction] = useState('create');

  const saveAll = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig(draft));
      notify('success', '通知配置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const testChannel = async (ch: 'telegram' | 'wechat' | 'custom') => {
    setTesting(ch);
    try {
      const res = await api.testMessageNotify(ch, draft);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setTesting('');
    }
  };

  return (
    <div className="space-y-4">
      <UnderlineTabs
        tabs={[
          { key: 'telegram', label: 'Telegram' },
          { key: 'wechat', label: '企业微信' },
          { key: 'custom', label: '自定义推送' },
          {
            key: 'webhook',
            label: '下游业务 Webhook',
            count: draft.outbound_webhooks.length,
          },
        ]}
        active={tab}
        onChange={setTab}
        right={
          tab === 'webhook' ? (
            <button
              type="button"
              onClick={() =>
                setEditWh({
                  idx: -1,
                  item: {
                    id: `wh-${Date.now()}`,
                    name: '下游接收器',
                    enabled: true,
                    url: 'http://127.0.0.1:9000/webhook',
                    timeout_seconds: 60,
                    secret: '',
                    format: 'native_json',
                    notify_unmatched: true,
                    expand_folder_delete: false,
                    headers: {},
                    custom_body_template:
                      '{\n  "action": "{{ACTION}}",\n  "path": "{{FILE_PATH}}"\n}',
                    path_mappings: [],
                    regex_mappings: [],
                  },
                })
              }
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加 Webhook
            </button>
          ) : (
            <div className="flex gap-2">
              <button
                type="button"
                disabled={testing !== ''}
                onClick={() => testChannel(tab)}
                className={btnSecondaryCls}
              >
                <Send className="h-3.5 w-3.5" /> 测试发送
              </button>
              <button
                type="button"
                disabled={saving || !isDirty}
                onClick={saveAll}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存配置'}
              </button>
            </div>
          )
        }
      />

      {tab === 'telegram' && (
        <Panel>
          <div className="max-w-2xl space-y-1">
            <FormRow label="启用">
              <div className="pt-1">
                <Switch
                  checked={draft.telegram.enabled}
                  onChange={(v) =>
                    setDraft({ ...draft, telegram: { ...draft.telegram, enabled: v } })
                  }
                />
              </div>
            </FormRow>
            <FormRow label="Bot Token" tip="已保存的密钥不会回显，留空保存将保留原值">
              <SecretInput
                value={draft.telegram.bot_token}
                onChange={(v) =>
                  setDraft({ ...draft, telegram: { ...draft.telegram, bot_token: v } })
                }
                placeholder="留空保持不变"
              />
            </FormRow>
            <FormRow label="Chat ID" required>
              <FieldInput
                value={draft.telegram.chat_id}
                onChange={(e) =>
                  setDraft({ ...draft, telegram: { ...draft.telegram, chat_id: e.target.value } })
                }
                placeholder="-1001234567890"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="用户白名单 ID" tip="逗号分隔">
              <FieldInput
                value={draft.telegram.user_whitelist}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    telegram: { ...draft.telegram, user_whitelist: e.target.value },
                  })
                }
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="使用系统代理">
              <div className="pt-1">
                <Switch
                  checked={draft.telegram.use_google_proxy}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      telegram: { ...draft.telegram, use_google_proxy: v },
                    })
                  }
                />
              </div>
            </FormRow>
            <FormRow label="推送事件" group>
              <div className="flex flex-wrap gap-5 pt-1">
                <Switch
                  checked={draft.telegram.notify_realtime_strm}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      telegram: { ...draft.telegram, notify_realtime_strm: v },
                    })
                  }
                  label="增量变更"
                />
                <Switch
                  checked={draft.telegram.notify_sync_task}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      telegram: { ...draft.telegram, notify_sync_task: v },
                    })
                  }
                  label="全量任务"
                />
                <Switch
                  checked={draft.telegram.notify_circuit_breaker}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      telegram: { ...draft.telegram, notify_circuit_breaker: v },
                    })
                  }
                  label="异常与拦截告警"
                />
                <Switch
                  checked={draft.telegram.notify_emby_event}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      telegram: { ...draft.telegram, notify_emby_event: v },
                    })
                  }
                  label="Emby 入库"
                />
              </div>
            </FormRow>
            <FormRow label="屏蔽词过滤" tip="分号分隔，支持正则表达式">
              <FieldInput
                value={draft.telegram.filter_words}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    telegram: { ...draft.telegram, filter_words: e.target.value },
                  })
                }
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </div>
        </Panel>
      )}

      {tab === 'wechat' && (
        <Panel>
          <div className="max-w-2xl space-y-1">
            <FormRow label="启用">
              <div className="pt-1">
                <Switch
                  checked={draft.wechat.enabled}
                  onChange={(v) =>
                    setDraft({ ...draft, wechat: { ...draft.wechat, enabled: v } })
                  }
                />
              </div>
            </FormRow>
            <FormRow label="接入模式">
              <FieldSelect
                value={draft.wechat.mode}
                onChange={(e) =>
                  setDraft({ ...draft, wechat: { ...draft.wechat, mode: e.target.value } })
                }
                className={selectCls}
              >
                <option value="app">自建应用 (CorpID + Secret + AgentId)</option>
                <option value="webhook_bot">群机器人 (Webhook Key)</option>
              </FieldSelect>
            </FormRow>
            {draft.wechat.mode !== 'webhook_bot' ? (
              <>
                <FormRow label="CorpID" required>
                  <FieldInput
                    value={draft.wechat.corpid}
                    onChange={(e) =>
                      setDraft({ ...draft, wechat: { ...draft.wechat, corpid: e.target.value } })
                    }
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
                <FormRow label="AppSecret" tip="已保存的密钥不会回显，留空保存将保留原值">
                  <SecretInput
                    value={draft.wechat.appsecret}
                    onChange={(v) =>
                      setDraft({ ...draft, wechat: { ...draft.wechat, appsecret: v } })
                    }
                    placeholder="留空保持不变"
                  />
                </FormRow>
                <FormRow label="AgentId" required>
                  <FieldInput
                    value={draft.wechat.agentid}
                    onChange={(e) =>
                      setDraft({ ...draft, wechat: { ...draft.wechat, agentid: e.target.value } })
                    }
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
                <FormRow label="接收成员">
                  <FieldInput
                    value={draft.wechat.touser}
                    onChange={(e) =>
                      setDraft({ ...draft, wechat: { ...draft.wechat, touser: e.target.value } })
                    }
                    placeholder="@all"
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
                <FormRow label="API 代理地址">
                  <FieldInput
                    value={draft.wechat.proxy_url}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        wechat: { ...draft.wechat, proxy_url: e.target.value },
                      })
                    }
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
              </>
            ) : (
              <FormRow label="Webhook Key" tip="已保存的密钥不会回显，留空保存将保留原值">
                <SecretInput
                  value={draft.wechat.bot_webhook_key}
                  onChange={(v) =>
                    setDraft({ ...draft, wechat: { ...draft.wechat, bot_webhook_key: v } })
                  }
                  placeholder="留空保持不变"
                />
              </FormRow>
            )}
            <FormRow label="推送事件" group>
              <div className="flex flex-wrap gap-5 pt-1">
                <Switch
                  checked={draft.wechat.notify_realtime_strm}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      wechat: { ...draft.wechat, notify_realtime_strm: v },
                    })
                  }
                  label="增量变更"
                />
                <Switch
                  checked={draft.wechat.notify_sync_task}
                  onChange={(v) =>
                    setDraft({ ...draft, wechat: { ...draft.wechat, notify_sync_task: v } })
                  }
                  label="全量任务"
                />
                <Switch
                  checked={draft.wechat.notify_circuit_breaker}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      wechat: { ...draft.wechat, notify_circuit_breaker: v },
                    })
                  }
                  label="异常告警"
                />
                <Switch
                  checked={draft.wechat.notify_emby_event}
                  onChange={(v) =>
                    setDraft({ ...draft, wechat: { ...draft.wechat, notify_emby_event: v } })
                  }
                  label="Emby 入库"
                />
              </div>
            </FormRow>
            <FormRow label="屏蔽词过滤">
              <FieldInput
                value={draft.wechat.filter_words}
                onChange={(e) =>
                  setDraft({ ...draft, wechat: { ...draft.wechat, filter_words: e.target.value } })
                }
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </div>
        </Panel>
      )}

      {tab === 'custom' && (
        <Panel>
          <div className="max-w-2xl space-y-1">
            <FormRow label="启用">
              <div className="pt-1">
                <Switch
                  checked={draft.custom_notify.enabled}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      custom_notify: { ...draft.custom_notify, enabled: v },
                    })
                  }
                />
              </div>
            </FormRow>
            <FormRow label="名称">
              <FieldInput
                value={draft.custom_notify.name}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    custom_notify: { ...draft.custom_notify, name: e.target.value },
                  })
                }
                className={inputCls}
              />
            </FormRow>
            <FormRow label="请求方法">
              <FieldSelect
                value={draft.custom_notify.method}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    custom_notify: { ...draft.custom_notify, method: e.target.value },
                  })
                }
                className={`${selectCls} w-36`}
              >
                <option value="POST">POST</option>
                <option value="GET">GET</option>
              </FieldSelect>
            </FormRow>
            <FormRow label="请求 URL" required>
              <FieldInput
                value={draft.custom_notify.url}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    custom_notify: { ...draft.custom_notify, url: e.target.value },
                  })
                }
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow
              label="请求头"
              tip="敏感请求头（如 Authorization、Token、Key 等）的值不会回显，留空保存将保留原值；删除整行可移除"
              group
            >
              <HeadersEditor
                headers={draft.custom_notify.headers}
                onChange={(h) =>
                  setDraft({
                    ...draft,
                    custom_notify: { ...draft.custom_notify, headers: h },
                  })
                }
              />
            </FormRow>
            {draft.custom_notify.method !== 'GET' && (
              <FormRow label="Body 模板" tip="可用占位符: {{title}}, {{content}}">
                <FieldTextarea
                  rows={4}
                  value={draft.custom_notify.body_template}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      custom_notify: {
                        ...draft.custom_notify,
                        body_template: e.target.value,
                      },
                    })
                  }
                  className={`${textareaCls} font-mono text-xs`}
                />
              </FormRow>
            )}
          </div>
        </Panel>
      )}

      {tab === 'webhook' && (
        <Panel noPad>
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>启用</th>
                <th className={tableThCls}>名称</th>
                <th className={tableThCls}>接收 URL</th>
                <th className={tableThCls}>报文格式</th>
                <th className={tableThCls}>超时</th>
                <th className={`${tableThCls} text-right`}>操作</th>
              </tr>
            </thead>
            <tbody>
              {draft.outbound_webhooks.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-10 text-center text-xs text-ink-muted">
                    暂无下游 Webhook
                  </td>
                </tr>
              ) : (
                draft.outbound_webhooks.map((wh, idx) => (
                  <tr key={wh.id}>
                    <td className={tableTdCls}>
                      <Switch
                        checked={wh.enabled}
                        ariaLabel={`启用 Webhook ${wh.name}`}
                        onChange={async (v) => {
                          const list = [...draft.outbound_webhooks];
                          list[idx] = { ...wh, enabled: v };
                          const next = { ...draft, outbound_webhooks: list };
                          await runSave(() => onSaveConfig(next));
                        }}
                      />
                    </td>
                    <td className={`${tableTdCls} font-medium`}>{wh.name}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{wh.url}</td>
                    <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                      {wh.format}
                    </td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{wh.timeout_seconds}s</td>
                    <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                      <div className="inline-flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => setEditWh({ idx, item: structuredClone(wh) })}
                          className={btnGhostCls}
                        >
                          编辑 / 测试
                        </button>
                        <button
                          type="button"
                          aria-label={`删除 Webhook ${wh.name}`}
                          onClick={async () => {
                            const next = {
                              ...draft,
                              outbound_webhooks: draft.outbound_webhooks.filter(
                                (_, i) => i !== idx
                              ),
                            };
                            await runSave(() => onSaveConfig(next));
                          }}
                          className={btnDangerCls}
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </Panel>
      )}

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={reset}
        onSave={saveAll}
        saveLabel="保存配置"
      />

      {/* 下游业务 Webhook 编辑弹窗 */}
      {editWh && (
        <Modal
          title={editWh.idx >= 0 ? '编辑下游 Webhook' : '添加下游 Webhook'}
          widthCls="max-w-2xl"
          onClose={() => setEditWh(null)}
          footer={
            <button type="button" onClick={saveWebhookModal} className={btnPrimaryCls}>
              保存
            </button>
          }
        >
          <FormRow label="名称" required>
            <FieldInput
              value={editWh.item.name}
              onChange={(e) =>
                setEditWh({ ...editWh, item: { ...editWh.item, name: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow label="接收 URL" required>
            <FieldInput
              value={editWh.item.url}
              onChange={(e) =>
                setEditWh({ ...editWh, item: { ...editWh.item, url: e.target.value } })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="报文格式">
            <FieldSelect
              value={editWh.item.format}
              onChange={(e) =>
                setEditWh({
                  ...editWh,
                  item: { ...editWh.item, format: e.target.value as WebhookFormat },
                })
              }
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
              editWh.idx >= 0
                ? '已保存的密钥不会回显，留空保存将保留原值；如需关闭 HMAC 签名请点击右侧清除按钮'
                : '可选，填写后发送请求将附带 HMAC 签名'
            }
          >
            <div className="flex items-center gap-1.5">
              <div className="flex-1">
                <SecretInput
                  value={editWh.item.secret}
                  onChange={(v) =>
                    setEditWh({
                      ...editWh,
                      item: { ...editWh.item, secret: v, clear_secret: false },
                    })
                  }
                  placeholder={
                    editWh.item.clear_secret
                      ? '保存后将清除密钥并关闭 HMAC 签名'
                      : editWh.idx >= 0
                        ? '留空保持不变'
                        : '可选，用于 HMAC 签名'
                  }
                />
              </div>
              {editWh.idx >= 0 && (
                <button
                  type="button"
                  onClick={() =>
                    setEditWh({
                      ...editWh,
                      item: {
                        ...editWh.item,
                        secret: '',
                        clear_secret: !editWh.item.clear_secret,
                      },
                    })
                  }
                  className={`${
                    editWh.item.clear_secret ? btnDangerCls : btnSecondaryCls
                  } whitespace-nowrap`}
                >
                  {editWh.item.clear_secret ? '取消清除' : '清除密钥'}
                </button>
              )}
            </div>
          </FormRow>
          <FormRow label="超时 (秒)">
            <FieldInput
              type="number"
              value={editWh.item.timeout_seconds}
              onChange={(e) =>
                setEditWh({
                  ...editWh,
                  item: { ...editWh.item, timeout_seconds: Number(e.target.value) || 60 },
                })
              }
              className={`${inputCls} font-mono text-xs w-32`}
            />
          </FormRow>
          <FormRow label="行为选项" group>
            <div className="flex flex-wrap gap-5 pt-1">
              <Switch
                checked={editWh.item.notify_unmatched}
                onChange={(v) =>
                  setEditWh({ ...editWh, item: { ...editWh.item, notify_unmatched: v } })
                }
                label="未匹配规则仍发送"
              />
              <Switch
                checked={editWh.item.expand_folder_delete}
                onChange={(v) =>
                  setEditWh({
                    ...editWh,
                    item: { ...editWh.item, expand_folder_delete: v },
                  })
                }
                label="目录删除展开为单文件"
              />
            </div>
          </FormRow>
          {editWh.item.format === 'custom_template' && (
            <FormRow label="Body 模板">
              <div className="space-y-1.5">
                <div className="flex flex-wrap gap-1">
                  {VARS.map((v) => (
                    <button
                      key={v}
                      type="button"
                      onClick={() =>
                        setEditWh({
                          ...editWh,
                          item: {
                            ...editWh.item,
                            custom_body_template: (editWh.item.custom_body_template || '') + v,
                          },
                        })
                      }
                      className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] hover:bg-blue-100"
                    >
                      {v}
                    </button>
                  ))}
                </div>
                <FieldTextarea
                  rows={4}
                  value={editWh.item.custom_body_template}
                  onChange={(e) =>
                    setEditWh({
                      ...editWh,
                      item: { ...editWh.item, custom_body_template: e.target.value },
                    })
                  }
                  className={`${textareaCls} font-mono text-xs`}
                />
              </div>
            </FormRow>
          )}
          <FormRow
            label="自定义请求头"
            tip="敏感请求头（如 Authorization、Token、Key 等）的值不会回显，留空保存将保留原值"
            group
          >
            <HeadersEditor
              headers={editWh.item.headers || {}}
              onChange={(h) => setEditWh({ ...editWh, item: { ...editWh.item, headers: h } })}
            />
          </FormRow>
          <FormRow label="正则路径替换" group>
            <RegexRulesEditor
              rules={editWh.item.regex_mappings || []}
              onChange={(next) =>
                setEditWh({ ...editWh, item: { ...editWh.item, regex_mappings: next } })
              }
              showTester={false}
            />
          </FormRow>
          <FormRow label="前缀替换" group>
            <PathRulesEditor
              rules={editWh.item.path_mappings}
              onChange={(next) =>
                setEditWh({ ...editWh, item: { ...editWh.item, path_mappings: next } })
              }
            />
          </FormRow>
          <FormRow label="模拟推送测试" group>
            <div className="flex gap-1.5">
              <select
                value={testAction}
                onChange={(e) => setTestAction(e.target.value)}
                className={`${selectCls} w-28`}
              >
                <option value="create">create</option>
                <option value="delete">delete</option>
              </select>
              <input
                value={testPath}
                onChange={(e) => setTestPath(e.target.value)}
                className={`${inputCls} font-mono text-xs flex-1`}
              />
              <button
                type="button"
                onClick={async () => {
                  try {
                    const res = await api.testOutboundWebhook(editWh.item, testPath, testAction);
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
      )}
    </div>
  );
}
