import type { AppConfig, WorkflowNode } from '../../../types';
import { Switch, inputCls, selectCls, textareaCls } from '../../UiPrimitives';

export interface IntegrationConfigEditorProps {
  selectedNode: WorkflowNode;
  config: AppConfig;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
}

export function IntegrationConfigEditor({
  selectedNode,
  config,
  onUpdateConfig,
}: IntegrationConfigEditorProps) {
  switch (selectedNode.kind) {
    case 'rclone_refresh':
      return (
        <div>
          <label className="block text-[11px] font-medium text-ink-muted mb-1">
            刷新目录路径（留空全盘刷新）
          </label>
          <input
            value={selectedNode.config.path || ''}
            onChange={(e) => onUpdateConfig({ path: e.target.value })}
            placeholder="留空 = 全盘刷新，或填 /pilipili2/pilipili/动漫"
            className={`${inputCls} font-mono text-xs`}
          />
        </div>
      );

    case 'emby_refresh':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">Emby 服务器</label>
            <select
              value={selectedNode.config.server_id || ''}
              onChange={(e) => onUpdateConfig({ server_id: e.target.value })}
              className={selectCls}
            >
              <option value="">全部已启用服务器</option>
              {config.emby_servers.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              刷新目录或文件路径
            </label>
            <input
              value={selectedNode.config.target_path || ''}
              onChange={(e) => onUpdateConfig({ target_path: e.target.value })}
              placeholder="/Media/strm/日本动画新番"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <Switch
            checked={Boolean(selectedNode.config.replace_all_metadata)}
            onChange={(v) => onUpdateConfig({ replace_all_metadata: v })}
            label="覆盖元数据"
          />
          <Switch
            checked={Boolean(selectedNode.config.replace_all_images)}
            onChange={(v) => onUpdateConfig({ replace_all_images: v })}
            label="重刷海报图"
          />
        </div>
      );

    case 'notify_message':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">通知标题</label>
            <input
              value={selectedNode.config.title || ''}
              onChange={(e) => onUpdateConfig({ title: e.target.value })}
              className={inputCls}
            />
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              通知正文（可用变量：
              {'{{workflow_name}} {{summary}} {{strm_created}} {{strm_deleted}}'}）
            </label>
            <textarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 text-xs`}
            />
          </div>
        </div>
      );

    case 'http_request':
      return (
        <div className="space-y-2.5">
          <div className="grid grid-cols-[90px_1fr] gap-1.5">
            <select
              value={selectedNode.config.method || 'POST'}
              onChange={(e) => onUpdateConfig({ method: e.target.value })}
              className={selectCls}
            >
              <option value="POST">POST</option>
              <option value="GET">GET</option>
              <option value="PUT">PUT</option>
            </select>
            <input
              value={selectedNode.config.url || ''}
              onChange={(e) => onUpdateConfig({ url: e.target.value })}
              placeholder="https://example.com/hook"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              JSON 请求体（支持模板变量）
            </label>
            <textarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 font-mono text-[11px]`}
            />
          </div>
        </div>
      );

    default:
      return null;
  }
}
