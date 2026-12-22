import { CapsuleBar } from '../../ui/CapsuleBar';
import { MetricStrip, MetricStripCell } from '../../ui/PrecisionPrimitives';
import { RingGauge } from '../../ui/RingGauge';
import {
  buildHealthCapsuleSegments,
  buildHealthCapsuleTitle,
  type AccountHealthStats,
} from './accountHealthStats';

interface AccountsHealthMetricStripProps {
  totalAccounts: number;
  oauthAccountsCount: number;
  saAccountsCount: number;
  healthStats: AccountHealthStats;
}

export function AccountsHealthMetricStrip({
  totalAccounts,
  oauthAccountsCount,
  saAccountsCount,
  healthStats,
}: AccountsHealthMetricStripProps) {
  return (
    <MetricStrip columns={4}>
      <MetricStripCell
        label="凭证总数"
        value={totalAccounts}
        sub={`OAuth ${oauthAccountsCount} · SA ${saAccountsCount}`}
      />
      <MetricStripCell
        label="号池健康度"
        topRight={
          <span className="font-mono text-[11px] text-ink-success tabular-nums">
            {healthStats.healthy} / {totalAccounts}
          </span>
        }
        value={
          <>
            {healthStats.healthyPct}
            <span className="ml-0.5 text-xs font-normal text-ink-muted">%</span>
          </>
        }
        right={
          <CapsuleBar
            title={buildHealthCapsuleTitle(healthStats)}
            segments={buildHealthCapsuleSegments(healthStats, totalAccounts)}
          />
        }
      />
      <MetricStripCell
        label="入池编排覆盖"
        value={
          <>
            {healthStats.pooledCount}
            <span className="text-xs font-normal text-ink-muted">/{totalAccounts}</span>
          </>
        }
        right={
          <span className="inline-flex items-center gap-1.5">
            <span className="font-mono text-[11px] text-ink-muted tabular-nums">
              {healthStats.pooledPct}%
            </span>
            <RingGauge
              percent={healthStats.pooledPct}
              size={19}
              tone="good"
              title={`已入池占比 ${healthStats.pooledPct}%`}
            />
          </span>
        }
      />
      <MetricStripCell
        label="异常 / 受限凭证"
        value={healthStats.cooling + healthStats.restricted + healthStats.dead}
        sub={`冷却 ${healthStats.cooling} · 受限 ${healthStats.restricted} · 失效 ${healthStats.dead}`}
      />
    </MetricStrip>
  );
}
