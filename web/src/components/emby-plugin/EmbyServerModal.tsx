import { useState } from 'react';
import type { EmbyServerConfig, EmbyTestResult } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { SecretInput } from '../ui/SecretInput';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { PathRulesEditor } from '../editors/RuleEditors';
import { buildTaskPathMapping } from './embyPluginHelpers';

interface EmbyServerModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<EmbyServerConfig>;
  dirty?: boolean;
  saving?: boolean;
  testing?: boolean;
  fieldErrors?: Record<string, string>;
  tasks: SyncTask[];
  testInfo: EmbyTestResult | null;
  onChangeItem: (next: EmbyServerConfig) => void;
  onTestConnection: () => Promise<void>;
  onSave: () => Promise<void>;
  onClose: () => void;
  onSelectLibraryLocation: (serverId: string, location: string) => void;
}

export function EmbyServerModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  testing = false,
  fieldErrors = {},
  tasks,
  testInfo,
  onChangeItem,
  onTestConnection,
  onSave,
  onClose,
  onSelectLibraryLocation,
}: EmbyServerModalProps) {
  const [helperTaskId, setHelperTaskId] = useState(tasks[0]?.id || '');
  const [helperEmbyDir, setHelperEmbyDir] = useState('/mnt/strm');

  const isEditing = editing.idx >= 0;
  const { item } = editing;

  const handleGeneratePathRule = () => {
    const mapping = buildTaskPathMapping(tasks, helperTaskId, helperEmbyDir);
    if (!mapping) return;
    onChangeItem({
      ...item,
      path_mappings: [...item.path_mappings, mapping],
    });
  };

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑 Emby 服务器' : '添加 Emby 服务器'}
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
          <button
            type="button"
            disabled={saving || testing}
            onClick={onTestConnection}
            className={btnSecondaryCls}
          >
            {testing ? '测试中...' : '测试连接并获取媒体库'}
          </button>
          <button type="button" disabled={saving} onClick={onSave} className={btnPrimaryCls}>
            {saving ? '保存中...' : '保存'}
          </button>
        </>
      )}
    >
      <FormRow label="名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => onChangeItem({ ...item, name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="内网地址 (Host)" required error={fieldErrors.host}>
        <FieldInput
          value={item.host}
          onChange={(e) => onChangeItem({ ...item, host: e.target.value })}
          placeholder="http://192.168.1.10:8096"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="公网地址" tip="用于入库消息卡片附带外部播放链接">
        <FieldInput
          value={item.public_host}
          onChange={(e) => onChangeItem({ ...item, public_host: e.target.value })}
          placeholder="https://emby.example.com"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="API Key"
        required={!isEditing}
        error={fieldErrors.api_key}
        tip={isEditing ? '已保存的 API Key 不会回显，留空保存将保留原值' : undefined}
      >
        <SecretInput
          value={item.api_key}
          onChange={(v) => onChangeItem({ ...item, api_key: v })}
          placeholder={isEditing ? '留空保持不变' : '请输入 Emby API Key'}
        />
      </FormRow>
      <FormRow label="通知延迟 (秒)" tip="文件写入后等待指定秒数再通知 Emby 扫库">
        <FieldInput
          type="number"
          min={0}
          value={item.time_delay}
          onChange={(e) => onChangeItem({ ...item, time_delay: Number(e.target.value) || 0 })}
          className={`${inputCls} font-mono text-xs w-32`}
        />
      </FormRow>
      <FormRow
        label="自动刷新触发"
        tip="开启「神医单集外挂字幕」后，新增或删除 .ass/.srt 等外挂字幕时将通过 StrmAssistant SyncMediaInfo 毫秒级刷新对应单集（0 次 ffprobe）"
        group
      >
        <div className="flex flex-wrap gap-5 pt-1">
          <Switch
            checked={item.refresh_on_strm}
            onChange={(v) => onChangeItem({ ...item, refresh_on_strm: v })}
            label="STRM 增删"
          />
          <Switch
            checked={item.refresh_on_metadata}
            onChange={(v) => onChangeItem({ ...item, refresh_on_metadata: v })}
            label="元数据变更"
          />
          <Switch
            checked={item.refresh_on_wash}
            onChange={(v) => onChangeItem({ ...item, refresh_on_wash: v })}
            label="同名洗版"
          />
          <Switch
            checked={Boolean(item.sync_subtitles_via_strm_assistant)}
            onChange={(v) => onChangeItem({ ...item, sync_subtitles_via_strm_assistant: v })}
            label="神医单集外挂字幕"
          />
        </div>
      </FormRow>
      <FormRow label="路径映射" tip="将本地 STRM 前缀映射为 Emby 路径" group>
        <div className="space-y-2">
          <PathRulesEditor
            rules={item.path_mappings}
            onChange={(next) => onChangeItem({ ...item, path_mappings: next })}
            fromPlaceholder="本地 STRM 目录"
            toPlaceholder="Emby 容器目录"
          />
          {tasks.length > 0 && (
            <div className="grid grid-cols-1 sm:grid-cols-[minmax(0,1fr)_150px_auto] gap-1.5 items-center pt-1">
              <select
                aria-label="选择用于生成路径映射的同步任务"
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
                aria-label="Emby 容器目标目录"
                value={helperEmbyDir}
                onChange={(e) => setHelperEmbyDir(e.target.value)}
                placeholder="Emby 目录"
                className={`${inputCls} font-mono text-xs min-w-0`}
              />
              <button
                type="button"
                onClick={handleGeneratePathRule}
                className={`${btnSecondaryCls} whitespace-nowrap`}
              >
                生成规则
              </button>
            </div>
          )}
        </div>
      </FormRow>

      {testInfo && (
        <div className="mt-3 rounded border border-border-success bg-surface-success/70 p-3 text-xs space-y-1.5">
          <div className="font-medium text-emerald-800 dark:text-emerald-300">
            {testInfo.server_name} · v{testInfo.version} ({testInfo.operating_system})
          </div>
          {!isEditing && (
            <div className="text-[11px] text-ink-muted">
              请先保存服务器后再点击媒体库路径跳转强制刷新
            </div>
          )}
          <div className="flex flex-wrap gap-1.5">
            {testInfo.libraries.flatMap((lib) =>
              lib.locations.map((loc, idx) => (
                <button
                  key={`${lib.item_id}-${idx}`}
                  type="button"
                  disabled={!isEditing}
                  onClick={() => {
                    if (isEditing) {
                      onSelectLibraryLocation(item.id, loc);
                    }
                  }}
                  className="rounded border border-border-default bg-surface-card px-2 py-0.5 font-mono text-[11px] hover:border-border-strong disabled:cursor-not-allowed disabled:opacity-60 disabled:hover:border-border-default"
                >
                  {lib.name}: {loc}
                </button>
              ))
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}
