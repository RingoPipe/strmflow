import { DeliveryDotMatrix } from '../ui/DeliveryDotMatrix';
import { MetricStrip, MetricStripCell } from '../ui/PrecisionPrimitives';

interface NotifyMetricsStripProps {
  activeChannels: number;
  enabledWebhooks: number;
  totalWebhooks: number;
  channelHealthStates: Array<'ok' | 'fail' | 'idle'>;
}

export function NotifyMetricsStrip({
  activeChannels,
  enabledWebhooks,
  totalWebhooks,
  channelHealthStates,
}: NotifyMetricsStripProps) {
  return (
    <MetricStrip columns={3}>
      <MetricStripCell
        label="已启用消息通道"
        value={
          <>
            {activeChannels}
            <span className="text-sm font-normal text-ink-muted"> / 3</span>
          </>
        }
        sub="Telegram · 企业微信 · 自定义"
      />
      <MetricStripCell
        label="下游业务 Webhook"
        value={
          <>
            {enabledWebhooks}
            <span className="text-sm font-normal text-ink-muted"> / {totalWebhooks}</span>
          </>
        }
        sub="启用 / 已配置"
      />
      <MetricStripCell
        label="通道与端点就绪矩阵"
        value={<DeliveryDotMatrix states={channelHealthStates} label="通道与端点就绪状态" />}
        sub={<span className="tabular-nums">共 {activeChannels + enabledWebhooks} 个活跃目标</span>}
      />
    </MetricStrip>
  );
}
