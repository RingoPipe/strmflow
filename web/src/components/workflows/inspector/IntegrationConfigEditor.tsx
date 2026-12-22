import type { AppConfig } from '../../../types/config';
import type { WorkflowNode } from '../../../types/workflows';
import { FieldInput, FieldSelect, FieldTextarea, FormField, Switch } from '../../ui/FormControls';
import { inputCls, selectCls, textareaCls } from '../../ui/styles';

const INSPECTOR_LABEL_CLS = 'block text-[11px] font-medium text-ink-muted mb-1';

interface IntegrationConfigEditorProps {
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
        <FormField label="刷新目录路径（留空全盘刷新）" labelClassName={INSPECTOR_LABEL_CLS}>
          <FieldInput
            value={selectedNode.config.path || ''}
            onChange={(e) => onUpdateConfig({ path: e.target.value })}
            placeholder="留空 = 全盘刷新，或填 /pilipili2/pilipili/动漫"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormField>
      );

    case 'emby_refresh':
      return (
        <div className="space-y-2.5">
          <FormField label="Emby 服务器" labelClassName={INSPECTOR_LABEL_CLS}>
            <FieldSelect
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
            </FieldSelect>
          </FormField>
          <FormField label="刷新目录或文件路径" labelClassName={INSPECTOR_LABEL_CLS}>
            <FieldInput
              value={selectedNode.config.target_path || ''}
              onChange={(e) => onUpdateConfig({ target_path: e.target.value })}
              placeholder="/Media/strm/日本动画新番"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormField>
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
          <FormField label="通知标题" labelClassName={INSPECTOR_LABEL_CLS}>
            <FieldInput
              value={selectedNode.config.title || ''}
              onChange={(e) => onUpdateConfig({ title: e.target.value })}
              className={inputCls}
            />
          </FormField>
          <FormField
            label={`通知正文（可用变量：{{workflow_name}} {{summary}} {{strm_created}} {{strm_deleted}}）`}
            labelClassName={INSPECTOR_LABEL_CLS}
          >
            <FieldTextarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 text-xs`}
            />
          </FormField>
        </div>
      );

    case 'http_request':
      return (
        <div className="space-y-2.5">
          <div className="grid grid-cols-[90px_1fr] gap-1.5">
            <select
              aria-label="HTTP 请求方法"
              value={selectedNode.config.method || 'POST'}
              onChange={(e) => onUpdateConfig({ method: e.target.value })}
              className={selectCls}
            >
              <option value="POST">POST</option>
              <option value="GET">GET</option>
              <option value="PUT">PUT</option>
            </select>
            <input
              aria-label="请求 URL"
              value={selectedNode.config.url || ''}
              onChange={(e) => onUpdateConfig({ url: e.target.value })}
              placeholder="https://example.com/hook"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <FormField label="JSON 请求体（支持模板变量）" labelClassName={INSPECTOR_LABEL_CLS}>
            <FieldTextarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 font-mono text-[11px]`}
            />
          </FormField>
        </div>
      );

    default:
      return null;
  }
}
