import { useState } from 'react';
import { Plus, Save, Trash2 } from 'lucide-react';
import type { AlistTarget, AppConfig, CloudStatusRule, RcloneTarget } from '../types';
import { api } from '../api';
import { useConfigDraft } from '../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../hooks/useUnsavedChangesGuard';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import {
  FieldInput,
  FieldSelect,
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
import { PathRulesEditor, RegexRulesEditor } from './editors/RuleEditors';
import { getErrorMessage } from '../utils/error';

export function StoragePanel({
  config,
  onSaveConfig,
  notify,
}: {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [tab, setTab] = useState<'rclone' | 'shared_regex' | 'alist' | 'mount'>('rclone');
  const confirmDialog = useConfirm();

  const [editRc, setEditRc] = useState<{ idx: number; item: RcloneTarget } | null>(null);
  const [editAl, setEditAl] = useState<{ idx: number; item: AlistTarget } | null>(null);
  const [editMount, setEditMount] = useState<{ idx: number; item: CloudStatusRule } | null>(null);
  const {
    draft: sharedRegex,
    setDraft: setSharedRegex,
    isDirty,
    reset,
    runSave,
  } = useConfigDraft(config.rclone_shared_mappings, {
    select: (rules) => rules || [],
  });
  const [saving, setSaving] = useState(false);

  useUnsavedChangesGuard(isDirty, { label: '挂载与缓存' });

  const saveSharedRegex = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig({ ...config, rclone_shared_mappings: sharedRegex }));
      notify('success', '共享正则已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const saveRcloneItem = async () => {
    if (!editRc) return;
    const list = [...config.rclone_targets];
    if (editRc.idx >= 0) list[editRc.idx] = editRc.item;
    else list.push(editRc.item);
    await onSaveConfig({ ...config, rclone_targets: list });
    setEditRc(null);
    notify('success', 'Rclone 实例已保存');
  };

  const saveAlistItem = async () => {
    if (!editAl) return;
    const list = [...config.alist_targets];
    if (editAl.idx >= 0) list[editAl.idx] = editAl.item;
    else list.push(editAl.item);
    await onSaveConfig({ ...config, alist_targets: list });
    setEditAl(null);
    notify('success', 'Alist 实例已保存');
  };

  const saveMountItem = async () => {
    if (!editMount) return;
    const list = [...config.mount_checks];
    if (editMount.idx >= 0) list[editMount.idx] = editMount.item;
    else list.push(editMount.item);
    await onSaveConfig({ ...config, mount_checks: list });
    setEditMount(null);
    notify('success', '掉盘检测规则已保存');
  };

  return (
    <div className="space-y-4">
      <UnderlineTabs
        tabs={[
          { key: 'rclone', label: 'Rclone 实例', count: config.rclone_targets.length },
          {
            key: 'shared_regex',
            label: 'Rclone 全局正则映射',
            count: config.rclone_shared_mappings.length,
          },
          { key: 'alist', label: 'Alist 实例', count: config.alist_targets.length },
          { key: 'mount', label: '掉盘检测', count: config.mount_checks.length },
        ]}
        active={tab}
        onChange={setTab}
        right={
          tab === 'rclone' ? (
            <button
              type="button"
              onClick={() =>
                setEditRc({
                  idx: -1,
                  item: {
                    id: `rc-${Date.now()}`,
                    name: 'Rclone 挂载',
                    enabled: true,
                    host: 'http://127.0.0.1:5572',
                    endpoint: '/vfs/refresh',
                    username: '',
                    password: '',
                    timeout_seconds: 60,
                    wait_sync: true,
                    mappings: [],
                    regex_mappings: [],
                  },
                })
              }
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加 Rclone
            </button>
          ) : tab === 'alist' ? (
            <button
              type="button"
              onClick={() =>
                setEditAl({
                  idx: -1,
                  item: {
                    id: `al-${Date.now()}`,
                    name: 'Alist 服务',
                    enabled: true,
                    host: 'http://127.0.0.1:5244',
                    token: '',
                    timeout_seconds: 60,
                    mappings: [],
                    regex_mappings: [],
                  },
                })
              }
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加 Alist
            </button>
          ) : tab === 'mount' ? (
            <button
              type="button"
              onClick={() =>
                setEditMount({
                  idx: -1,
                  item: {
                    id: `mnt-${Date.now()}`,
                    name: '默认挂载检测',
                    enabled: true,
                    sign_file: '',
                    sign_file_url: '',
                  },
                })
              }
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加检测组
            </button>
          ) : (
            <button
              type="button"
              disabled={saving || !isDirty}
              onClick={saveSharedRegex}
              className={btnPrimaryCls}
            >
              <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存规则'}
            </button>
          )
        }
      />

      {tab === 'rclone' && (
        <Panel noPad>
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>启用</th>
                <th className={tableThCls}>名称</th>
                <th className={tableThCls}>RC 地址</th>
                <th className={tableThCls}>接口路径</th>
                <th className={tableThCls}>等待同步</th>
                <th className={tableThCls}>映射规则数</th>
                <th className={`${tableThCls} text-right`}>操作</th>
              </tr>
            </thead>
            <tbody>
              {config.rclone_targets.length === 0 ? (
                <tr>
                  <td colSpan={7} className="py-10 text-center text-xs text-ink-muted">
                    暂无 Rclone RC 实例
                  </td>
                </tr>
              ) : (
                config.rclone_targets.map((rc, idx) => (
                  <tr key={rc.id}>
                    <td className={tableTdCls}>
                      <Switch
                        checked={rc.enabled}
                        ariaLabel={`启用 Rclone ${rc.name}`}
                        onChange={async (v) => {
                          const list = [...config.rclone_targets];
                          list[idx] = { ...rc, enabled: v };
                          await onSaveConfig({ ...config, rclone_targets: list });
                        }}
                      />
                    </td>
                    <td className={`${tableTdCls} font-medium`}>{rc.name}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{rc.host}</td>
                    <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                      {rc.endpoint}
                    </td>
                    <td className={`${tableTdCls} text-xs`}>{rc.wait_sync ? '是' : '否'}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>
                      {rc.mappings.length + (rc.regex_mappings?.length || 0)}
                    </td>
                    <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                      <div className="inline-flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              const res = await api.testRclone(rc);
                              notify('success', res.message);
                            } catch (e: unknown) {
                              notify('error', getErrorMessage(e));
                            }
                          }}
                          className={btnGhostCls}
                        >
                          测试
                        </button>
                        <button
                          type="button"
                          onClick={() => setEditRc({ idx, item: structuredClone(rc) })}
                          className={btnGhostCls}
                        >
                          编辑
                        </button>
                        <button
                          type="button"
                          aria-label={`删除 Rclone ${rc.name}`}
                          onClick={async () => {
                            if (
                              !(await confirmDialog({
                                title: '删除 Rclone 实例',
                                message: `删除 Rclone「${rc.name}」？`,
                                confirmLabel: '确认删除',
                              }))
                            ) {
                              return;
                            }
                            await onSaveConfig({
                              ...config,
                              rclone_targets: config.rclone_targets.filter((_, i) => i !== idx),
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

      {tab === 'shared_regex' && (
        <Panel title="全局 Rclone 正则路径映射">
          <RegexRulesEditor rules={sharedRegex} onChange={setSharedRegex} showTester={true} />
        </Panel>
      )}

      {tab === 'alist' && (
        <Panel noPad>
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>启用</th>
                <th className={tableThCls}>名称</th>
                <th className={tableThCls}>服务地址</th>
                <th className={tableThCls}>路径规则数</th>
                <th className={`${tableThCls} text-right`}>操作</th>
              </tr>
            </thead>
            <tbody>
              {config.alist_targets.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-10 text-center text-xs text-ink-muted">
                    暂无 Alist 实例
                  </td>
                </tr>
              ) : (
                config.alist_targets.map((al, idx) => (
                  <tr key={al.id}>
                    <td className={tableTdCls}>
                      <Switch
                        checked={al.enabled}
                        ariaLabel={`启用 Alist ${al.name}`}
                        onChange={async (v) => {
                          const list = [...config.alist_targets];
                          list[idx] = { ...al, enabled: v };
                          await onSaveConfig({ ...config, alist_targets: list });
                        }}
                      />
                    </td>
                    <td className={`${tableTdCls} font-medium`}>{al.name}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{al.host}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{al.mappings.length}</td>
                    <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            const res = await api.testAlist(al);
                            notify('success', res.message);
                          } catch (e: unknown) {
                            notify('error', getErrorMessage(e));
                          }
                        }}
                        className={btnGhostCls}
                      >
                        测试
                      </button>
                      <button
                        type="button"
                        onClick={() => setEditAl({ idx, item: structuredClone(al) })}
                        className={btnGhostCls}
                      >
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除 Alist ${al.name}`}
                        onClick={async () => {
                          if (
                            !(await confirmDialog({
                              title: '删除 Alist 实例',
                              message: `删除 Alist「${al.name}」？`,
                              confirmLabel: '确认删除',
                            }))
                          ) {
                            return;
                          }
                          await onSaveConfig({
                            ...config,
                            alist_targets: config.alist_targets.filter((_, i) => i !== idx),
                          });
                        }}
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </Panel>
      )}

      {tab === 'mount' && (
        <Panel noPad>
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>启用</th>
                <th className={tableThCls}>配置组名称</th>
                <th className={tableThCls}>本地标志文件 (sign_file)</th>
                <th className={tableThCls}>远程探活 URL</th>
                <th className={`${tableThCls} text-right`}>操作</th>
              </tr>
            </thead>
            <tbody>
              {config.mount_checks.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-10 text-center text-xs text-ink-muted">
                    暂无掉盘检测配置组
                  </td>
                </tr>
              ) : (
                config.mount_checks.map((m, idx) => (
                  <tr key={m.id}>
                    <td className={tableTdCls}>
                      <Switch
                        checked={m.enabled}
                        ariaLabel={`启用掉盘检测 ${m.name}`}
                        onChange={async (v) => {
                          const list = [...config.mount_checks];
                          list[idx] = { ...m, enabled: v };
                          await onSaveConfig({ ...config, mount_checks: list });
                        }}
                      />
                    </td>
                    <td className={`${tableTdCls} font-medium`}>{m.name}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{m.sign_file || '-'}</td>
                    <td className={`${tableTdCls} font-mono text-xs`}>{m.sign_file_url || '-'}</td>
                    <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            const res = await api.testMountCheck(m);
                            notify('success', res.message);
                          } catch (e: unknown) {
                            notify('error', getErrorMessage(e));
                          }
                        }}
                        className={btnGhostCls}
                      >
                        探活测试
                      </button>
                      <button
                        type="button"
                        onClick={() => setEditMount({ idx, item: structuredClone(m) })}
                        className={btnGhostCls}
                      >
                        编辑
                      </button>
                      <button
                        type="button"
                        aria-label={`删除掉盘检测 ${m.name}`}
                        onClick={async () => {
                          await onSaveConfig({
                            ...config,
                            mount_checks: config.mount_checks.filter((_, i) => i !== idx),
                          });
                        }}
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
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
        onSave={saveSharedRegex}
        saveLabel="保存规则"
      />

      {/* Rclone 编辑弹窗 */}
      {editRc && (
        <Modal
          title={editRc.idx >= 0 ? '编辑 Rclone 实例' : '添加 Rclone 实例'}
          widthCls="max-w-2xl"
          onClose={() => setEditRc(null)}
          footer={
            <>
              <button
                type="button"
                onClick={async () => {
                  try {
                    const res = await api.testRclone(editRc.item);
                    notify('success', res.message);
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
                  }
                }}
                className={btnSecondaryCls}
              >
                测试连接
              </button>
              <button type="button" onClick={saveRcloneItem} className={btnPrimaryCls}>
                保存
              </button>
            </>
          }
        >
          <FormRow label="实例名称" required>
            <FieldInput
              value={editRc.item.name}
              onChange={(e) =>
                setEditRc({ ...editRc, item: { ...editRc.item, name: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow label="RC 地址" required>
            <FieldInput
              value={editRc.item.host}
              onChange={(e) =>
                setEditRc({ ...editRc, item: { ...editRc.item, host: e.target.value } })
              }
              placeholder="http://127.0.0.1:5572"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="刷新端点">
            <FieldSelect
              value={editRc.item.endpoint || '/vfs/refresh'}
              onChange={(e) =>
                setEditRc({ ...editRc, item: { ...editRc.item, endpoint: e.target.value } })
              }
              className={`${selectCls} font-mono text-xs`}
            >
              <option value="/vfs/refresh">/vfs/refresh</option>
              <option value="/rc/vfs/refresh">/rc/vfs/refresh</option>
            </FieldSelect>
          </FormRow>
          <FormRow label="用户名">
            <FieldInput
              value={editRc.item.username}
              onChange={(e) =>
                setEditRc({ ...editRc, item: { ...editRc.item, username: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow
            label="密码"
            tip={
              editRc.idx >= 0
                ? '已保存的密码不会回显，留空保存将保留原值；如需移除 Basic Auth 密码请点击右侧清除按钮'
                : '可选，用于 Rclone RC Basic Auth 鉴权'
            }
          >
            <div className="flex items-center gap-1.5">
              <div className="flex-1">
                <SecretInput
                  value={editRc.item.password}
                  onChange={(v) =>
                    setEditRc({
                      ...editRc,
                      item: { ...editRc.item, password: v, clear_password: false },
                    })
                  }
                  placeholder={
                    editRc.item.clear_password
                      ? '保存后将清除已保存密码'
                      : editRc.idx >= 0
                        ? '留空保持不变'
                        : '可选'
                  }
                />
              </div>
              {editRc.idx >= 0 && (
                <button
                  type="button"
                  onClick={() =>
                    setEditRc({
                      ...editRc,
                      item: {
                        ...editRc.item,
                        password: '',
                        clear_password: !editRc.item.clear_password,
                      },
                    })
                  }
                  className={`${
                    editRc.item.clear_password ? btnDangerCls : btnSecondaryCls
                  } whitespace-nowrap`}
                >
                  {editRc.item.clear_password ? '取消清除' : '清除密码'}
                </button>
              )}
            </div>
          </FormRow>
          <FormRow label="超时时间 (秒)">
            <FieldInput
              type="number"
              value={editRc.item.timeout_seconds}
              onChange={(e) =>
                setEditRc({
                  ...editRc,
                  item: { ...editRc.item, timeout_seconds: Number(e.target.value) || 60 },
                })
              }
              className={`${inputCls} font-mono text-xs w-32`}
            />
          </FormRow>
          <FormRow label="阻塞等待完成" tip="等待 Rclone 刷新返回后再继续下一步">
            <Switch
              checked={editRc.item.wait_sync}
              onChange={(v) => setEditRc({ ...editRc, item: { ...editRc.item, wait_sync: v } })}
            />
          </FormRow>
          <FormRow label="专属正则映射" group>
            <RegexRulesEditor
              rules={editRc.item.regex_mappings || []}
              sharedRules={config.rclone_shared_mappings}
              onChange={(next) =>
                setEditRc({ ...editRc, item: { ...editRc.item, regex_mappings: next } })
              }
              showTester={false}
            />
          </FormRow>
          <FormRow label="前缀替换" group>
            <PathRulesEditor
              rules={editRc.item.mappings}
              onChange={(next) =>
                setEditRc({ ...editRc, item: { ...editRc.item, mappings: next } })
              }
            />
          </FormRow>
        </Modal>
      )}

      {/* Alist 编辑弹窗 */}
      {editAl && (
        <Modal
          title={editAl.idx >= 0 ? '编辑 Alist 实例' : '添加 Alist 实例'}
          widthCls="max-w-xl"
          onClose={() => setEditAl(null)}
          footer={
            <>
              <button
                type="button"
                onClick={async () => {
                  try {
                    const res = await api.testAlist(editAl.item);
                    notify('success', res.message);
                  } catch (e: unknown) {
                    notify('error', getErrorMessage(e));
                  }
                }}
                className={btnSecondaryCls}
              >
                测试连接
              </button>
              <button type="button" onClick={saveAlistItem} className={btnPrimaryCls}>
                保存
              </button>
            </>
          }
        >
          <FormRow label="名称" required>
            <FieldInput
              value={editAl.item.name}
              onChange={(e) =>
                setEditAl({ ...editAl, item: { ...editAl.item, name: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow label="Alist 地址" required>
            <FieldInput
              value={editAl.item.host}
              onChange={(e) =>
                setEditAl({ ...editAl, item: { ...editAl.item, host: e.target.value } })
              }
              placeholder="http://127.0.0.1:5244"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow
            label="管理 Token"
            required={editAl.idx < 0}
            tip={editAl.idx >= 0 ? '已保存的 Token 不会回显，留空保存将保留原值' : undefined}
          >
            <SecretInput
              value={editAl.item.token}
              onChange={(v) => setEditAl({ ...editAl, item: { ...editAl.item, token: v } })}
              placeholder={editAl.idx >= 0 ? '留空保持不变' : ''}
            />
          </FormRow>
          <FormRow label="路径前缀映射" group>
            <PathRulesEditor
              rules={editAl.item.mappings}
              onChange={(next) =>
                setEditAl({ ...editAl, item: { ...editAl.item, mappings: next } })
              }
            />
          </FormRow>
        </Modal>
      )}

      {/* 掉盘检测组编辑弹窗 */}
      {editMount && (
        <Modal
          title={editMount.idx >= 0 ? '编辑掉盘检测组' : '添加掉盘检测组'}
          widthCls="max-w-lg"
          onClose={() => setEditMount(null)}
          footer={
            <button type="button" onClick={saveMountItem} className={btnPrimaryCls}>
              保存
            </button>
          }
        >
          <FormRow label="配置组名称" required>
            <FieldInput
              value={editMount.item.name}
              onChange={(e) =>
                setEditMount({ ...editMount, item: { ...editMount.item, name: e.target.value } })
              }
              className={inputCls}
            />
          </FormRow>
          <FormRow
            label="本地标志文件"
            tip="挂载盘内固定存在的文件路径；若读取不到则判定为掉盘并中止同步"
          >
            <FieldInput
              value={editMount.item.sign_file}
              onChange={(e) =>
                setEditMount({
                  ...editMount,
                  item: { ...editMount.item, sign_file: e.target.value },
                })
              }
              placeholder="/mnt/rclone/gd/.mount_ok"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="远程探活 URL" tip="直链服务健康检查 HTTP 地址">
            <FieldInput
              value={editMount.item.sign_file_url}
              onChange={(e) =>
                setEditMount({
                  ...editMount,
                  item: { ...editMount.item, sign_file_url: e.target.value },
                })
              }
              placeholder="http://127.0.0.1:5244/api/public/settings"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </Modal>
      )}
    </div>
  );
}
