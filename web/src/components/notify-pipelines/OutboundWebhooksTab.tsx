import { Trash2 } from 'lucide-react';
import type { OutboundWebhookConfig } from '../../types';
import {
  Panel,
  ScrollableTable,
  Switch,
  btnDangerCls,
  btnGhostCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';

export function OutboundWebhooksTab({
  webhooks,
  onToggleEnabled,
  onEdit,
  onDelete,
}: {
  webhooks: OutboundWebhookConfig[];
  onToggleEnabled: (idx: number, enabled: boolean) => Promise<void>;
  onEdit: (idx: number, webhook: OutboundWebhookConfig) => void;
  onDelete: (idx: number) => Promise<void>;
}) {
  return (
    <Panel noPad>
      <ScrollableTable label="下游 Webhook 列表">
        <thead>
          <tr>
            <th scope="col" className={tableThCls}>
              启用
            </th>
            <th scope="col" className={tableThCls}>
              名称
            </th>
            <th scope="col" className={tableThCls}>
              接收 URL
            </th>
            <th scope="col" className={tableThCls}>
              报文格式
            </th>
            <th scope="col" className={tableThCls}>
              超时
            </th>
            <th scope="col" className={`${tableThCls} text-right`}>
              操作
            </th>
          </tr>
        </thead>
        <tbody className="sf-tbody">
          {webhooks.length === 0 ? (
            <tr>
              <td colSpan={6} className="py-10 text-center text-xs text-ink-muted">
                暂无下游 Webhook
              </td>
            </tr>
          ) : (
            webhooks.map((wh, idx) => (
              <tr key={wh.id}>
                <td className={tableTdCls}>
                  <Switch
                    checked={wh.enabled}
                    ariaLabel={`启用 Webhook ${wh.name}`}
                    onChange={(v) => void onToggleEnabled(idx, v)}
                  />
                </td>
                <td className={`${tableTdCls} font-medium`}>{wh.name}</td>
                <td className={`${tableTdCls} font-mono text-xs`}>{wh.url}</td>
                <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>{wh.format}</td>
                <td className={`${tableTdCls} font-mono text-xs`}>{wh.timeout_seconds}s</td>
                <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                  <div className="inline-flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => onEdit(idx, structuredClone(wh))}
                      className={btnGhostCls}
                    >
                      编辑 / 测试
                    </button>
                    <button
                      type="button"
                      aria-label={`删除 Webhook ${wh.name}`}
                      onClick={() => void onDelete(idx)}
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
      </ScrollableTable>
    </Panel>
  );
}
