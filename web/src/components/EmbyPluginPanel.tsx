import { useState } from 'react';
import { Plus, RefreshCw, Save, Trash2 } from 'lucide-react';
import type {
  AppConfig,
  EmbyServerConfig,
  EmbyTestResult,
  SyncTask,
} from '../types';
import { api } from '../api';
import { useConfigArrayModal } from '../hooks/useConfigArrayModal';
import { useConfigDraft } from '../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../hooks/useUnsavedChangesGuard';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import {
  FieldInput,
  FieldSelect,
  CopyButton,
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
  useConfirm,
} from './UiPrimitives';
import { PathRulesEditor } from './editors/RuleEditors';
import { getErrorMessage } from '../utils/error';

function generateRandomSecretHex(bytes = 16): string {
  const buf = new Uint8Array(bytes);
  crypto.getRandomValues(buf);
  return Array.from(buf, (b) => b.toString(16).padStart(2, '0')).join('');
}

export function EmbyPluginPanel({
  config,
  tasks,
  onSaveConfig,
  notify,
}: {
  config: AppConfig;
  tasks: SyncTask[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [tab, setTab] = useState<'servers' | 'refresh' | 'webhook'>('servers');
  const confirmDialog = useConfirm();

  const {
    editing: editSrv,
    setEditing: setEditSrv,
    save: saveServerInternal,
  } = useConfigArrayModal<EmbyServerConfig>({
    items: config.emby_servers,
    onSaveList: (list) => onSaveConfig({ ...config, emby_servers: list }),
    validate: (item, isEditing) =>
      !item.name.trim() || !item.host.trim() || (!isEditing && !item.api_key.trim())
        ? isEditing
          ? '请填写名称与内网地址'
          : '请填写名称、内网地址与 API Key'
        : null,
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Emby 服务器已保存',
  });
  const [testInfo, setTestInfo] = useState<EmbyTestResult | null>(null);
  const [helperTaskId, setHelperTaskId] = useState(tasks[0]?.id || '');
  const [helperEmbyDir, setHelperEmbyDir] = useState('/mnt/strm');

  // Force refresh form
  const [forceServerId, setForceServerId] = useState('');
  const [forcePath, setForcePath] = useState('');
  const [replaceAllMeta, setReplaceAllMeta] = useState(false);
  const [replaceAllImages, setReplaceAllImages] = useState(true);
  const [forcing, setForcing] = useState(false);
  const [forceLogs, setForceLogs] = useState<string[]>([]);

  // Webhook form
  const {
    draft: webhookCfg,
    setDraft: setWebhookCfg,
    isDirty,
    reset,
    runSave,
  } = useConfigDraft(config.emby_webhook);
  const [saving, setSaving] = useState(false);

  useUnsavedChangesGuard(isDirty, { label: '媒体服务器' });

  const saveWebhookConfig = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig({ ...config, emby_webhook: webhookCfg }));
      notify('success', 'Emby Webhook 配置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const saveServer = async () => {
    if (await saveServerInternal()) {
      setTestInfo(null);
    }
  };

  const inboundBase = `${
    (config.server.public_url?.trim() || window.location.origin).replace(/\/+$/, '')
  }/api/webhook/emby`;
  const hasVisibleWebhookSecret = webhookCfg.callback_secret.trim().length > 0;
  const inboundUrl = hasVisibleWebhookSecret
    ? `${inboundBase}?token=${encodeURIComponent(webhookCfg.callback_secret.trim())}`
    : `${inboundBase}?token=<已隐藏，留空保持不变，点击重置生成新密钥>`;

  return (
    <div className="space-y-4">
      <UnderlineTabs
        tabs={[
          { key: 'servers', label: '服务器列表', count: config.emby_servers.length },
          { key: 'refresh', label: '手动指定路径刷新' },
          { key: 'webhook', label: 'Webhook 回调与同步删除' },
        ]}
        active={tab}
        onChange={setTab}
        right={
          tab === 'servers' ? (
            <button
              type="button"
              onClick={() => {
                setTestInfo(null);
                setEditSrv({
                  idx: -1,
                  item: {
                    id: `emby-${Date.now()}`,
                    name: config.emby_servers.length === 0 ? '主 Emby' : 'Emby 从节点',
                    enabled: true,
                    host: 'http://127.0.0.1:8096',
                    public_host: '',
                    api_key: '',
                    time_delay: 1,
                    refresh_on_strm: true,
                    refresh_on_metadata: true,
                    refresh_on_wash: true,
                    path_mappings: [],
                  },
                });
              }}
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加服务器
            </button>
          ) : tab === 'webhook' ? (
            <button
              type="button"
              disabled={saving || !isDirty}
              onClick={saveWebhookConfig}
              className={btnPrimaryCls}
            >
              <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存配置'}
            </button>
          ) : undefined
        }
      />

      {tab === 'servers' && (
        <Panel noPad>
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>启用</th>
                <th className={tableThCls}>名称</th>
                <th className={tableThCls}>内网地址</th>
                <th className={tableThCls}>公网地址</th>
                <th className={tableThCls}>延迟</th>
                <th className={tableThCls}>触发范围</th>
                <th className={tableThCls}>路径映射</th>
                <th className={`${tableThCls} text-right`}>操作</th>
              </tr>
            </thead>
            <tbody>
              {config.emby_servers.length === 0 ? (
                <tr>
                  <td colSpan={8} className="py-10 text-center text-xs text-ink-muted">
                    暂未添加 Emby / Jellyfin 服务器
                  </td>
                </tr>
              ) : (
                config.emby_servers.map((srv, idx) => (
                  <tr key={srv.id}>
                    <td className={tableTdCls}>
                      <Switch
                        checked={srv.enabled}
                        ariaLabel={`启用服务器 ${srv.name}`}
                        onChange={async (v) => {
                          const list = [...config.emby_servers];
                          list[idx] = { ...srv, enabled: v };
                          await onSaveConfig({ ...config, emby_servers: list });
                        }}
                      />
                    </td>
                    <td className={`${tableTdCls} font-medium`}>
                      {srv.name}
                      {idx === 0 && (
                        <span className="ml-1.5 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-ink-muted">
                          主服
                        </span>
                      )}
                    </td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{srv.host}</td>
                    <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                      {srv.public_host || '-'}
                    </td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{srv.time_delay}s</td>
                    <td className={`${tableTdCls} text-xs text-slate-600 dark:text-zinc-400`}>
                      {[
                        srv.refresh_on_strm && 'STRM',
                        srv.refresh_on_metadata && '元数据',
                        srv.refresh_on_wash && '洗版',
                      ]
                        .filter(Boolean)
                        .join(' / ')}
                    </td>
                    <td className={`${tableTdCls} font-mono text-xs`}>
                      {srv.path_mappings.length} 条
                    </td>
                    <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                      <div className="inline-flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              const res = await api.testEmbyServer(srv);
                              notify(
                                'success',
                                `${res.server_name} v${res.version} (${res.libraries.length} 个媒体库)`
                              );
                            } catch (e: unknown) {
                              notify('error', getErrorMessage(e));
                            }
                          }}
                          className={btnGhostCls}
                        >
                          测试连接
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setTestInfo(null);
                            setEditSrv({ idx, item: structuredClone(srv) });
                          }}
                          className={btnGhostCls}
                        >
                          编辑
                        </button>
                        <button
                          type="button"
                          aria-label={`删除服务器 ${srv.name}`}
                          onClick={async () => {
                            if (
                              !(await confirmDialog({
                                title: '删除服务器',
                                message: `删除服务器「${srv.name}」？`,
                                confirmLabel: '确认删除',
                              }))
                            ) {
                              return;
                            }
                            await onSaveConfig({
                              ...config,
                              emby_servers: config.emby_servers.filter((_, i) => i !== idx),
                            });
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

      {tab === 'refresh' && (
        <Panel title="指定路径强制刷新">
          <div className="max-w-2xl space-y-1">
            <FormRow label="目标服务器">
              <FieldSelect
                value={forceServerId}
                onChange={(e) => setForceServerId(e.target.value)}
                className={selectCls}
              >
                <option value="">全部已启用服务器</option>
                {config.emby_servers.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name} ({s.host})
                  </option>
                ))}
              </FieldSelect>
            </FormRow>
            <FormRow
              label="目录或文件路径"
              required
              tip="支持填写本地 STRM 路径（自动套用路径映射）或 Emby 容器内路径"
            >
              <FieldInput
                value={forcePath}
                onChange={(e) => setForcePath(e.target.value)}
                placeholder="/media/strm/动漫/葬送的芙莉莲"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="刷新选项" group>
              <div className="flex flex-wrap gap-6 pt-1">
                <Switch
                  checked={replaceAllMeta}
                  onChange={setReplaceAllMeta}
                  label="覆盖现有元数据 (ReplaceAllMetadata)"
                />
                <Switch
                  checked={replaceAllImages}
                  onChange={setReplaceAllImages}
                  label="重刷海报图片 (ReplaceAllImages)"
                />
              </div>
            </FormRow>
            <FormRow label="操作" group>
              <button
                type="button"
                disabled={forcing}
                onClick={async () => {
                  if (!forcePath.trim()) {
                    notify('error', '请填写刷新路径');
                    return;
                  }
                  setForcing(true);
                  try {
                    const res = await api.embyForceRefresh({
                      server_id: forceServerId || undefined,
                      target_path: forcePath.trim(),
                      replace_all_metadata: replaceAllMeta,
                      replace_all_images: replaceAllImages,
                    });
                    setForceLogs(res.results);
                    notify('success', '已下发刷新指令');
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
                  } finally {
                    setForcing(false);
                  }
                }}
                className={btnPrimaryCls}
              >
                <RefreshCw className={`h-3.5 w-3.5 ${forcing ? 'animate-spin' : ''}`} />
                立即刷新
              </button>
            </FormRow>
            {forceLogs.length > 0 && (
              <div className="mt-2 rounded bg-zinc-950 p-2.5 font-mono text-xs text-emerald-400 space-y-1">
                {forceLogs.map((l, i) => (
                  <div key={i}>{l}</div>
                ))}
              </div>
            )}
          </div>
        </Panel>
      )}

      {tab === 'webhook' && (
        <Panel title="Emby Webhook 接收端配置">
          <div className="max-w-2xl space-y-1">
            <FormRow
              label="回调接收 URL"
              tip="在 Emby 后台 Webhooks 中添加此地址，请求格式选择 application/json；已保存的密钥不会回显，点击重置密钥并保存即可生成新地址"
            >
              <div className="flex gap-1.5">
                <FieldInput
                  readOnly
                  value={inboundUrl}
                  className={`${inputCls} font-mono text-xs flex-1 bg-slate-50 dark:bg-zinc-950`}
                />
                {hasVisibleWebhookSecret && <CopyButton text={inboundUrl} />}
                <button
                  type="button"
                  onClick={() =>
                    setWebhookCfg({
                      ...webhookCfg,
                      callback_secret: generateRandomSecretHex(16),
                    })
                  }
                  className={btnSecondaryCls}
                >
                  重置密钥
                </button>
              </div>
            </FormRow>
            <FormRow label="新入库转发通知" tip="收到 library.new 事件后转发至已启用的消息渠道">
              <div className="pt-1">
                <Switch
                  checked={webhookCfg.push_library_new_to_notify}
                  onChange={(v) =>
                    setWebhookCfg({ ...webhookCfg, push_library_new_to_notify: v })
                  }
                />
              </div>
            </FormRow>
            <FormRow
              label="Emby 同步删除"
              tip="收到 library.deleted 事件后自动反向清理本地对应的 .strm 文件（不删除网盘源文件）"
            >
              <div className="pt-1">
                <Switch
                  checked={webhookCfg.sync_delete_enabled}
                  onChange={(v) => setWebhookCfg({ ...webhookCfg, sync_delete_enabled: v })}
                />
              </div>
            </FormRow>
            {webhookCfg.sync_delete_enabled && (
              <FormRow label="排除保护关键词" tip="命中任一关键词的目录忽略删除事件，分号分隔">
                <FieldInput
                  value={webhookCfg.sync_delete_exclude_dirs}
                  onChange={(e) =>
                    setWebhookCfg({
                      ...webhookCfg,
                      sync_delete_exclude_dirs: e.target.value,
                    })
                  }
                  placeholder="收藏;纪录片"
                  className={inputCls}
                />
              </FormRow>
            )}
          </div>
        </Panel>
      )}

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={reset}
        onSave={saveWebhookConfig}
        saveLabel="保存配置"
      />

      {/* Emby 服务器编辑弹窗 */}
      {editSrv && (
        <Modal
          title={editSrv.idx >= 0 ? '编辑 Emby 服务器' : '添加 Emby 服务器'}
          widthCls="max-w-2xl"
          onClose={() => setEditSrv(null)}
          footer={
            <>
              <button
                type="button"
                onClick={async () => {
                  try {
                    const res = await api.testEmbyServer(editSrv.item);
                    setTestInfo(res);
                    notify('success', `连接成功: ${res.server_name} v${res.version}`);
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
                  }
                }}
                className={btnSecondaryCls}
              >
                测试连接并获取媒体库
              </button>
              <button type="button" onClick={saveServer} className={btnPrimaryCls}>
                保存
              </button>
            </>
          }
        >
          <FormRow label="名称" required>
            <FieldInput
              value={editSrv.item.name}
              onChange={(e) =>
                setEditSrv({ ...editSrv, item: { ...editSrv.item, name: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow label="内网地址 (Host)" required>
            <FieldInput
              value={editSrv.item.host}
              onChange={(e) =>
                setEditSrv({ ...editSrv, item: { ...editSrv.item, host: e.target.value } })
              }
              placeholder="http://192.168.1.10:8096"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="公网地址" tip="用于入库消息卡片附带外部播放链接">
            <FieldInput
              value={editSrv.item.public_host}
              onChange={(e) =>
                setEditSrv({
                  ...editSrv,
                  item: { ...editSrv.item, public_host: e.target.value },
                })
              }
              placeholder="https://emby.example.com"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow
            label="API Key"
            required={editSrv.idx < 0}
            tip={editSrv.idx >= 0 ? '已保存的 API Key 不会回显，留空保存将保留原值' : undefined}
          >
            <SecretInput
              value={editSrv.item.api_key}
              onChange={(v) =>
                setEditSrv({ ...editSrv, item: { ...editSrv.item, api_key: v } })
              }
              placeholder={editSrv.idx >= 0 ? '留空保持不变' : '请输入 Emby API Key'}
            />
          </FormRow>
          <FormRow label="通知延迟 (秒)" tip="文件写入后等待指定秒数再通知 Emby 扫库">
            <FieldInput
              type="number"
              min={0}
              value={editSrv.item.time_delay}
              onChange={(e) =>
                setEditSrv({
                  ...editSrv,
                  item: { ...editSrv.item, time_delay: Number(e.target.value) || 0 },
                })
              }
              className={`${inputCls} font-mono text-xs w-32`}
            />
          </FormRow>
          <FormRow label="自动刷新触发" group>
            <div className="flex flex-wrap gap-5 pt-1">
              <Switch
                checked={editSrv.item.refresh_on_strm}
                onChange={(v) =>
                  setEditSrv({ ...editSrv, item: { ...editSrv.item, refresh_on_strm: v } })
                }
                label="STRM 增删"
              />
              <Switch
                checked={editSrv.item.refresh_on_metadata}
                onChange={(v) =>
                  setEditSrv({
                    ...editSrv,
                    item: { ...editSrv.item, refresh_on_metadata: v },
                  })
                }
                label="元数据变更"
              />
              <Switch
                checked={editSrv.item.refresh_on_wash}
                onChange={(v) =>
                  setEditSrv({ ...editSrv, item: { ...editSrv.item, refresh_on_wash: v } })
                }
                label="同名洗版"
              />
            </div>
          </FormRow>
          <FormRow
            label="路径映射"
            tip="将本软件生成的本地 STRM 路径前缀替换为 Emby 容器内的挂载路径前缀"
           group>
            <div className="space-y-2">
              <PathRulesEditor
                rules={editSrv.item.path_mappings}
                onChange={(next) =>
                  setEditSrv({ ...editSrv, item: { ...editSrv.item, path_mappings: next } })
                }
                fromPlaceholder="本地 STRM 目录"
                toPlaceholder="Emby 容器目录"
              />
              {tasks.length > 0 && (
                <div className="grid grid-cols-1 sm:grid-cols-[minmax(0,1fr)_150px_auto] gap-1.5 items-center pt-1">
                  <select
                    value={helperTaskId}
                    onChange={(e) => setHelperTaskId(e.target.value)}
                    className={`${selectCls} text-xs min-w-0`}
                  >
                    {tasks.map((t) => (
                      <option key={t.id} value={t.id}>
                        按任务：{t.name} ({t.strm_output_dir})
                      </option>
                    ))}
                  </select>
                  <input
                    value={helperEmbyDir}
                    onChange={(e) => setHelperEmbyDir(e.target.value)}
                    placeholder="Emby 目录"
                    className={`${inputCls} font-mono text-xs min-w-0`}
                  />
                  <button
                    type="button"
                    onClick={() => {
                      const t = tasks.find((x) => x.id === (helperTaskId || tasks[0]?.id));
                      if (!t) return;
                      setEditSrv({
                        ...editSrv,
                        item: {
                          ...editSrv.item,
                          path_mappings: [
                            ...editSrv.item.path_mappings,
                            { from_prefix: t.strm_output_dir, to_prefix: helperEmbyDir.trim() },
                          ],
                        },
                      });
                    }}
                    className={`${btnSecondaryCls} whitespace-nowrap`}
                  >
                    生成规则
                  </button>
                </div>
              )}
            </div>
          </FormRow>

          {testInfo && (
            <div className="mt-3 rounded border border-emerald-200 dark:border-emerald-900 bg-emerald-50/50 dark:bg-emerald-950/30 p-3 text-xs space-y-1.5">
              <div className="font-medium text-emerald-800 dark:text-emerald-300">
                {testInfo.server_name} · v{testInfo.version} ({testInfo.operating_system})
              </div>
              <div className="flex flex-wrap gap-1.5">
                {testInfo.libraries.flatMap((lib) =>
                  lib.locations.map((loc, idx) => (
                    <button
                      key={`${lib.item_id}-${idx}`}
                      type="button"
                      onClick={() => {
                        setForceServerId(editSrv.item.id);
                        setForcePath(loc);
                        setEditSrv(null);
                        setTab('refresh');
                      }}
                      className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 font-mono text-[11px] hover:border-blue-500"
                    >
                      {lib.name}: {loc}
                    </button>
                  ))
                )}
              </div>
            </div>
          )}
        </Modal>
      )}
    </div>
  );
}
