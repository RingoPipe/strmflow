import { memo, useId, useMemo } from 'react';
import { ArrowRight, KeyRound } from 'lucide-react';
import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ModuleTabKey } from '../../../types/common';
import { RingGauge } from '../../ui/RingGauge';

export interface PoolHealthWidgetProps {
  variant: string;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  onNavigate: (tab: ModuleTabKey) => void;
}

const STRATEGY_LABELS: Record<string, string> = {
  least_inflight: '最小并发',
  round_robin: '轮询',
  failover: '主备切换',
};

export const PoolHealthWidget = memo(function PoolHealthWidget({
  variant,
  accounts,
  pools,
  accountHealth,
  onNavigate,
}: PoolHealthWidgetProps) {
  const headingId = useId();
  const safeAccounts = useMemo(() => (Array.isArray(accounts) ? accounts : []), [accounts]);
  const safePools = useMemo(() => (Array.isArray(pools) ? pools : []), [pools]);
  const safeHealth = useMemo(
    () => (Array.isArray(accountHealth) ? accountHealth : []),
    [accountHealth]
  );

  const stats = useMemo(() => {
    const healthMap = new Map<string, AccountHealthSnapshot>();
    for (const h of safeHealth) {
      if (h?.account_id) healthMap.set(h.account_id, h);
    }

    let healthy = 0;
    let cooling = 0;
    let restricted = 0;
    let dead = 0;
    let latencySum = 0;
    let latencyCount = 0;

    for (const h of safeHealth) {
      if (h.status === 'healthy') healthy += 1;
      else if (h.status === 'cooling') cooling += 1;
      else if (h.status === 'restricted') restricted += 1;
      else if (h.status === 'dead') dead += 1;

      if (typeof h.avg_latency_ms === 'number' && h.avg_latency_ms > 0) {
        latencySum += h.avg_latency_ms;
        latencyCount += 1;
      }
    }

    const total = safeHealth.length > 0 ? safeHealth.length : safeAccounts.length;
    const healthyPercent = total > 0 ? Math.round((healthy / total) * 100) : 100;
    const avgLatency = latencyCount > 0 ? Math.round(latencySum / latencyCount) : 0;
    const tone: 'good' | 'warn' | 'bad' =
      dead > 0 || healthyPercent < 60 ? 'bad' : cooling > 0 || restricted > 0 ? 'warn' : 'good';

    return {
      healthMap,
      total,
      healthy,
      cooling,
      restricted,
      dead,
      healthyPercent,
      avgLatency,
      tone,
    };
  }, [safeAccounts.length, safeHealth]);

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary truncate">
            号池与凭据健康
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
            {stats.total}
          </span>
        </div>
        <button
          type="button"
          onClick={() => onNavigate('accounts')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>账号与号池</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      {stats.total === 0 ? (
        <div className="flex-1 px-4 py-8 flex flex-col items-center justify-center text-center gap-1.5">
          <KeyRound className="h-4 w-4 text-ink-muted" aria-hidden="true" />
          <div className="text-[12.5px] font-medium text-ink-primary">暂无已授权账号</div>
          <div className="text-[11.5px] text-ink-muted">
            接入 OAuth 或 SA 凭据后将实时评估健康度
          </div>
        </div>
      ) : variant === 'breakdown' ? (
        <div className="p-3.5 flex-1 flex flex-col gap-2">
          {safePools.length === 0 ? (
            <div className="py-5 text-center text-xs text-ink-muted">
              尚未创建多账号调度池（当前共 {stats.total} 个独立账号）
            </div>
          ) : (
            <ul className="space-y-2">
              {safePools.slice(0, 5).map((pool) => {
                const ids = Array.isArray(pool.account_ids) ? pool.account_ids : [];
                const okCount = ids.filter(
                  (id) => stats.healthMap.get(id)?.status === 'healthy'
                ).length;
                const pct = ids.length > 0 ? Math.round((okCount / ids.length) * 100) : 0;
                const poolTone: 'good' | 'warn' | 'bad' =
                  pct < 50 ? 'bad' : pct < 100 ? 'warn' : 'good';
                return (
                  <li key={pool.id}>
                    <button
                      type="button"
                      onClick={() => onNavigate('accounts')}
                      className="w-full rounded-xl border border-border-subtle bg-surface-subtle/40 hover:bg-surface-subtle px-3 py-2 flex items-center justify-between gap-2 text-left transition-colors"
                    >
                      <div className="min-w-0">
                        <div className="text-xs font-medium text-ink-primary truncate">
                          {pool.name}
                        </div>
                        <div className="text-[11px] text-ink-muted">
                          {STRATEGY_LABELS[pool.strategy] ?? pool.strategy} · 并发{' '}
                          {pool.max_concurrency}
                        </div>
                      </div>
                      <div className="shrink-0 flex items-center gap-2 font-mono text-xs tabular-nums">
                        <RingGauge
                          percent={pct}
                          size={18}
                          tone={poolTone}
                          title={`${pool.name} 健康率 ${pct}%`}
                        />
                        <span className="text-ink-primary">
                          {okCount}/{ids.length}
                        </span>
                      </div>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      ) : (
        <div className="p-4 flex-1 flex flex-col justify-between gap-4">
          <div className="flex items-center gap-4">
            <RingGauge
              percent={stats.healthyPercent}
              size={52}
              strokeWidth={4.5}
              tone={stats.tone}
              title={`账号整体健康度 ${stats.healthyPercent}%`}
            />
            <div className="min-w-0">
              <div className="flex items-baseline gap-1.5 font-mono tabular-nums">
                <span className="text-[24px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
                  {stats.healthyPercent}%
                </span>
                <span className="text-xs text-ink-muted">可用率</span>
              </div>
              <div className="mt-1 text-[11.5px] text-ink-muted tabular-nums">
                {safePools.length} 个号池
                {stats.avgLatency > 0 ? ` · 均延迟 ${stats.avgLatency} ms` : ''}
              </div>
            </div>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs tabular-nums">
            <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-2">
              <div className="text-[11px] text-ink-muted">健康</div>
              <div className="mt-0.5 font-mono font-semibold text-ink-success">{stats.healthy}</div>
            </div>
            <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-2">
              <div className="text-[11px] text-ink-muted">冷却</div>
              <div className="mt-0.5 font-mono font-semibold text-ink-warning">{stats.cooling}</div>
            </div>
            <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-2">
              <div className="text-[11px] text-ink-muted">受限</div>
              <div className="mt-0.5 font-mono font-semibold text-ink-secondary">
                {stats.restricted}
              </div>
            </div>
            <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-2">
              <div className="text-[11px] text-ink-muted">失效</div>
              <div className="mt-0.5 font-mono font-semibold text-ink-danger">{stats.dead}</div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
});
