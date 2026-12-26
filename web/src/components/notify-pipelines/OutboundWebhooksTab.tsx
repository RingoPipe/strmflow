import { Trash2 } from 'lucide-react';
import type { OutboundWebhookConfig } from '../../types/config';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Switch } from '../ui/FormControls';
import { btnDangerCls, btnGhostCls, tableTdCls, tableThCls } from '../ui/styles';

export function OutboundWebhooksTab({
  webhooks,
  busy = false,
  onToggleEnabled,
  onEdit,
  onDelete,
}: {
  webhooks: OutboundWebhookConfig[];
  busy?: boolean;
  onToggleEnabled: (idx: number, enabled: boolean) => Promise<void>;
  onEdit: (idx: number, webhook: OutboundWebhookConfig) => void;
  onDelete: (idx: number) => Promise<void>;
}) {
  const isMobile = useIsMobile();

  return (
    <Panel noPad title="下游 Webhook" count={webhooks.length}>
      {isMobile ? (
        webhooks.length === 0 ? (
          <div className="py-10 text-center text-xs text-ink-muted">暂无下游 Webhook</div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {webhooks.map((wh, idx) => (
              <div key={wh.id} className="p-3.5 space-y-2.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-medium text-sm text-ink-primary break-words">
                      {wh.name}
                    </div>
                    <div className="mt-0.5 font-mono text-xs text-ink-secondary break-all">
                      {wh.url}
                    </div>
                    <div className="mt-0.5 font-mono text-[11px] text-ink-muted tabular-nums">
                      {wh.format} · 超时 {wh.timeout_seconds}s
                    </div>
                  </div>
                  <Switch
                    checked={wh.enabled}
                    disabled={busy}
                    ariaLabel={`启用 Webhook ${wh.name}`}
                    onChange={(v) => void onToggleEnabled(idx, v)}
                  />
                </div>
                <div className="flex flex-wrap items-center justify-end gap-1.5 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    onClick={() => onEdit(idx, structuredClone(wh))}
                    className={btnGhostCls}
                  >
                    编辑 / 测试
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    aria-label={`删除 Webhook ${wh.name}`}
                    onClick={() => void onDelete(idx)}
                    className={btnDangerCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )
      ) : (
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
                      disabled={busy}
                      ariaLabel={`启用 Webhook ${wh.name}`}
                      onChange={(v) => void onToggleEnabled(idx, v)}
                    />
                  </td>
                  <td className={`${tableTdCls} font-medium`}>{wh.name}</td>
                  <td className={`${tableTdCls} font-mono text-xs`}>{wh.url}</td>
                  <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>{wh.format}</td>
                  <td className={`${tableTdCls} font-mono text-xs tabular-nums`}>
                    {wh.timeout_seconds}s
                  </td>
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
                        disabled={busy}
                        aria-label={`删除 Webhook ${wh.name}`}
                        onClick={() => void onDelete(idx)}
                        className={btnDangerCls}
                      >
                        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      </button>
                    </div>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </ScrollableTable>
      )}
    </Panel>
  );
}
