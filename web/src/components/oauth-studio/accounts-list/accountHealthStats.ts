import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../../types/accounts';
import type { CapsuleSegment } from '../../ui/CapsuleBar';

export interface AccountHealthStats {
  healthy: number;
  restricted: number;
  cooling: number;
  dead: number;
  disabled: number;
  healthyPct: number;
  pooledCount: number;
  pooledPct: number;
}

export function computeAccountHealthStats(
  accounts: GoogleAccount[],
  healthMap: Map<string, AccountHealthSnapshot>,
  pools: AccountPool[]
): AccountHealthStats {
  let healthy = 0;
  let restricted = 0;
  let cooling = 0;
  let dead = 0;
  let disabled = 0;
  for (const acc of accounts) {
    const health = healthMap.get(acc.id);
    const st = health?.status ?? (acc.enabled === false ? 'disabled' : 'healthy');
    if (st === 'disabled' || acc.enabled === false) disabled += 1;
    else if (st === 'dead') dead += 1;
    else if (st === 'cooling') cooling += 1;
    else if (st === 'restricted' || (st === 'healthy' && (health?.denied_drives?.length ?? 0) > 0))
      restricted += 1;
    else healthy += 1;
  }
  const total = Math.max(accounts.length, 1);
  const healthyPct = accounts.length === 0 ? 100 : Number(((healthy / total) * 100).toFixed(1));
  const pooledIds = new Set(pools.flatMap((p) => p.account_ids));
  const pooledCount = accounts.filter((a) => pooledIds.has(a.id)).length;
  const pooledPct = accounts.length === 0 ? 0 : Math.round((pooledCount / total) * 100);
  return { healthy, restricted, cooling, dead, disabled, healthyPct, pooledCount, pooledPct };
}

export function buildHealthCapsuleTitle(stats: AccountHealthStats): string {
  return `${stats.healthy} 健康 · ${stats.restricted} 受限 · ${stats.cooling} 冷却 · ${stats.dead} 失效${stats.disabled > 0 ? ` · ${stats.disabled} 停用` : ''}`;
}

export function buildHealthCapsuleSegments(
  stats: AccountHealthStats,
  totalAccounts: number
): CapsuleSegment[] {
  if (totalAccounts === 0) {
    return [{ key: 'empty', percent: 100, tone: 'neutral' }];
  }
  return [
    {
      key: 'good',
      percent: (stats.healthy / totalAccounts) * 100,
      tone: 'good',
    },
    {
      key: 'warn',
      percent: ((stats.cooling + stats.restricted) / totalAccounts) * 100,
      tone: 'warn',
    },
    {
      key: 'bad',
      percent: (stats.dead / totalAccounts) * 100,
      tone: 'bad',
    },
    {
      key: 'disabled',
      percent: (stats.disabled / totalAccounts) * 100,
      tone: 'neutral',
    },
  ];
}
