import {
  CopyButton,
  FieldInput,
  FormRow,
  Panel,
  Switch,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';
import type { EmbyWebhookConfig, EmbyWebhookUrlInfo } from './embyPluginTypes';

interface EmbyWebhookTabProps {
  webhookCfg: EmbyWebhookConfig;
  webhookUrlInfo: EmbyWebhookUrlInfo;
  onChangeWebhookCfg: (next: EmbyWebhookConfig) => void;
  onResetSecret: () => void;
}

export function EmbyWebhookTab({
  webhookCfg,
  webhookUrlInfo,
  onChangeWebhookCfg,
  onResetSecret,
}: EmbyWebhookTabProps) {
  return (
    <Panel title="Emby Webhook 接收端配置">
      <div className="max-w-2xl space-y-1">
        <FormRow
          label="回调接收 URL"
          tip="在 Emby 添加为 JSON 回调"
          extra="请求格式选 application/json；已保存密钥不回显，可点重置密钥生成新地址。"
        >
          <div className="flex gap-1.5">
            <FieldInput
              readOnly
              value={webhookUrlInfo.inboundUrl}
              className={`${inputCls} font-mono text-xs flex-1 bg-slate-50 dark:bg-surface-canvas`}
            />
            {webhookUrlInfo.hasVisibleSecret && <CopyButton text={webhookUrlInfo.inboundUrl} />}
            <button type="button" onClick={onResetSecret} className={btnSecondaryCls}>
              重置密钥
            </button>
          </div>
        </FormRow>
        <FormRow label="新入库转发通知" tip="新入库事件转发至已启用消息渠道">
          <div className="pt-1">
            <Switch
              checked={webhookCfg.push_library_new_to_notify}
              onChange={(v) => onChangeWebhookCfg({ ...webhookCfg, push_library_new_to_notify: v })}
            />
          </div>
        </FormRow>
        <FormRow
          label="Emby 同步删除"
          tip="收到删除事件时清理本地 .strm"
          extra="收到 library.deleted 时仅清理本地 .strm 文件，不删除网盘源文件。"
        >
          <div className="pt-1">
            <Switch
              checked={webhookCfg.sync_delete_enabled}
              onChange={(v) => onChangeWebhookCfg({ ...webhookCfg, sync_delete_enabled: v })}
            />
          </div>
        </FormRow>
        {webhookCfg.sync_delete_enabled && (
          <FormRow label="排除保护关键词" tip="命中任一关键词的目录忽略删除事件，分号分隔">
            <FieldInput
              value={webhookCfg.sync_delete_exclude_dirs}
              onChange={(e) =>
                onChangeWebhookCfg({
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
  );
}
