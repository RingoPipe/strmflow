import { Copy, RefreshCw } from 'lucide-react';
import type { DriveRecord, SyncTask, WorkflowNode } from '../../../types';
import { btnGhostCls, inputCls, selectCls } from '../../UiPrimitives';
import { CRON_PRESETS } from './inspectorHelpers';

export interface TriggerConfigEditorProps {
  selectedNode: WorkflowNode;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
  onCopyWebhook: () => void;
  onRotateWebhookToken: () => void;
}

export function TriggerConfigEditor({
  selectedNode,
  drives,
  tasks,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onUpdateConfig,
  onCopyWebhook,
  onRotateWebhookToken,
}: TriggerConfigEditorProps) {
  switch (selectedNode.kind) {
    case 'trigger_cron':
      return (
        <div className="space-y-2">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              5 段 Cron 表达式（分 时 日 月 周，本地时区）
            </label>
            <input
              value={selectedNode.config.cron || ''}
              onChange={(e) => onUpdateConfig({ cron: e.target.value })}
              placeholder="0 3 * * *"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <div className="flex flex-wrap gap-1">
            {CRON_PRESETS.map((p) => (
              <button
                key={p.val}
                type="button"
                onClick={() => onUpdateConfig({ cron: p.val })}
                className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300 hover:border-blue-400"
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>
      );

    case 'trigger_webhook':
      return (
        <div className="space-y-2">
          <label className="block text-[11px] font-medium text-ink-muted">
            专属触发接口（无需登录 Cookie，凭 token 鉴权）
          </label>
          <div className="flex gap-1">
            <input
              readOnly
              value={webhookUrl}
              className={`${inputCls} font-mono text-[11px] bg-slate-50 dark:bg-zinc-950`}
            />
            {visibleWebhookToken && (
              <button
                type="button"
                onClick={onCopyWebhook}
                className={btnGhostCls}
                title="复制触发地址"
              >
                <Copy className="h-3.5 w-3.5" />
              </button>
            )}
            <button
              type="button"
              disabled={rotatingToken}
              onClick={onRotateWebhookToken}
              className={btnGhostCls}
              title="重置 Webhook 密钥"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`} />
            </button>
          </div>
          <p className="text-[11px] text-ink-muted">
            {visibleWebhookToken
              ? '当前密钥仅展示一次，请及时复制保存。'
              : '已有密钥已隐藏，留空保存不会清除；点击右侧按钮可重置生成新密钥。'}{' '}
            支持 POST JSON 请求体，下游条件节点和通知模板可通过 <code>{'{{payload}}'}</code>{' '}
            引用；加 <code>&amp;async=true</code> 可异步立即返回。
          </p>
        </div>
      );

    case 'trigger_event':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              监听内部事件
            </label>
            <select
              value={selectedNode.config.event_type || 'drive_push_completed'}
              onChange={(e) => onUpdateConfig({ event_type: e.target.value })}
              className={selectCls}
            >
              <option value="drive_push_completed">网盘 Push / 增量同步完成</option>
              <option value="task_completed">指定同步任务完成</option>
              <option value="circuit_breaker_triggered">防炸库熔断告警触发</option>
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              限定网盘（留空不限）
            </label>
            <select
              value={selectedNode.config.drive_id || ''}
              onChange={(e) => onUpdateConfig({ drive_id: e.target.value })}
              className={selectCls}
            >
              <option value="">任意网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              限定同步任务（留空不限）
            </label>
            <select
              value={selectedNode.config.task_id || ''}
              onChange={(e) => onUpdateConfig({ task_id: e.target.value })}
              className={selectCls}
            >
              <option value="">任意任务</option>
              {tasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </div>
        </div>
      );

    default:
      return null;
  }
}
