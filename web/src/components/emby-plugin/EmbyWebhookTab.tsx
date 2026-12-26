import { CopyButton } from '../ui/CopyButton';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { Panel } from '../ui/Layout';
import { btnSecondaryCls, inputCls } from '../ui/styles';
import { JELLYFIN_WEBHOOK_TEMPLATE } from './embyPluginHelpers';
import type {
  EmbyServerWebhookUrl,
  EmbyWebhookConfig,
  EmbyWebhookUrlInfo,
} from './embyPluginTypes';

interface EmbyWebhookTabProps {
  webhookCfg: EmbyWebhookConfig;
  webhookUrlInfo: EmbyWebhookUrlInfo;
  serverWebhookUrls?: EmbyServerWebhookUrl[];
  onChangeWebhookCfg: (next: EmbyWebhookConfig) => void;
  onResetSecret: () => void;
}

export function EmbyWebhookTab({
  webhookCfg,
  webhookUrlInfo,
  serverWebhookUrls = [],
  onChangeWebhookCfg,
  onResetSecret,
}: EmbyWebhookTabProps) {
  return (
    <Panel title="Emby / Jellyfin Webhook 接收端配置">
      <div className="max-w-2xl space-y-1">
        <FormRow
          label="Emby 回调 URL"
          tip="通用回调地址，兼容单节点或按名称/路径自动匹配"
          extra="请求格式选 application/json；已保存密钥不回显，可点重置密钥生成新地址。"
        >
          <div className="flex gap-1.5">
            <FieldInput
              readOnly
              value={webhookUrlInfo.inboundUrl}
              className={`${inputCls} font-mono text-xs flex-1 bg-surface-subtle dark:bg-surface-canvas`}
            />
            {webhookUrlInfo.hasVisibleSecret && <CopyButton text={webhookUrlInfo.inboundUrl} />}
            <button type="button" onClick={onResetSecret} className={btnSecondaryCls}>
              重置密钥
            </button>
          </div>
        </FormRow>
        <FormRow
          label="Jellyfin 回调 URL"
          tip="Jellyfin Webhook Plugin 专属别名（与 Emby 共享同一密钥校验与路径安全隔离）"
          extra="在 Jellyfin Webhook 插件中添加 Generic Destination，勾选 ItemAdded / ItemDeleted，请求头设置 Content-Type: application/json。"
        >
          <div className="flex gap-1.5">
            <FieldInput
              readOnly
              value={webhookUrlInfo.jellyfinInboundUrl}
              className={`${inputCls} font-mono text-xs flex-1 bg-surface-subtle dark:bg-surface-canvas`}
            />
            {webhookUrlInfo.hasVisibleSecret && (
              <CopyButton text={webhookUrlInfo.jellyfinInboundUrl} />
            )}
          </div>
        </FormRow>
        <FormRow
          group
          label="Jellyfin 模板片段"
          tip="复制到 Jellyfin Webhook Plugin 的 Template 文本框中即可支持入库通知与同步删除"
        >
          <div className="rounded-lg border border-border-default bg-surface-subtle/60 dark:bg-surface-canvas p-3 space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11.5px] font-medium text-ink-secondary">
                Jellyfin Webhook Plugin JSON Template
              </span>
              <CopyButton text={JELLYFIN_WEBHOOK_TEMPLATE} />
            </div>
            <pre className="text-[11.5px] leading-5 font-mono text-ink-secondary overflow-x-auto whitespace-pre">
              {JELLYFIN_WEBHOOK_TEMPLATE}
            </pre>
          </div>
        </FormRow>
        {serverWebhookUrls.length >= 2 && (
          <FormRow
            group
            label="按服务器专属回调 URL"
            tip="多节点推荐：填入对应 Emby 服务器，精准绑定来源节点"
          >
            <div className="rounded-lg border border-border-default bg-surface-elevated overflow-hidden">
              {serverWebhookUrls.map((item) => {
                const displayName = item.serverName || item.serverId;
                return (
                  <div
                    key={item.serverId}
                    className="p-3 border-b border-border-default last:border-b-0 flex flex-col sm:flex-row sm:items-center gap-2.5"
                  >
                    <div className="flex items-center gap-2 shrink-0 sm:min-w-[136px]">
                      <span
                        title={displayName}
                        className="text-xs font-medium text-ink-primary truncate max-w-[110px]"
                      >
                        {displayName}
                      </span>
                      <MetaTag>{item.enabled ? '已启用' : '已停用'}</MetaTag>
                    </div>
                    <div className="flex-1 flex items-center gap-1.5 min-w-0">
                      <input
                        type="text"
                        readOnly
                        aria-label={`${displayName} 回调接收 URL`}
                        value={item.inboundUrl}
                        className={`${inputCls} font-mono text-xs flex-1 min-w-0 bg-surface-subtle dark:bg-surface-canvas`}
                      />
                      {webhookUrlInfo.hasVisibleSecret && <CopyButton text={item.inboundUrl} />}
                    </div>
                  </div>
                );
              })}
            </div>
          </FormRow>
        )}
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
