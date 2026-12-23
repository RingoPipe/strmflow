import type { AccountPool, GoogleAccount } from '../../types/accounts';
import { countDistinctProjects } from './carrierProjects';

export interface CarrierSummary {
  accountCount: number;
  projectCount: number;
  isPool: boolean;
  poolName: string;
}

export interface CarrierLookupIndex {
  poolsById: Map<string, AccountPool>;
  accountsById: Map<string, GoogleAccount>;
  poolSummaryById: Map<string, CarrierSummary>;
}

function buildAccountsByIdMap(accounts: GoogleAccount[]): Map<string, GoogleAccount> {
  const accountsById = new Map<string, GoogleAccount>();
  for (const account of accounts) {
    if (!accountsById.has(account.id)) {
      accountsById.set(account.id, account);
    }
  }
  return accountsById;
}

function summarizePoolCarrier(
  pool: AccountPool,
  accountsById: Map<string, GoogleAccount>
): CarrierSummary {
  const members: GoogleAccount[] = [];
  for (const id of pool.account_ids) {
    const account = accountsById.get(id);
    if (account && account.enabled) {
      members.push(account);
    }
  }
  const n = members.length || pool.account_ids.length;
  return {
    accountCount: Math.max(1, n),
    projectCount: members.length > 0 ? countDistinctProjects(members) : 1,
    isPool: n > 1 || Boolean(pool),
    poolName: pool.name,
  };
}

export function buildCarrierLookupIndex(
  pools: AccountPool[],
  accounts: GoogleAccount[]
): CarrierLookupIndex {
  const accountsById = buildAccountsByIdMap(accounts);
  const poolsById = new Map<string, AccountPool>();
  const poolSummaryById = new Map<string, CarrierSummary>();
  for (const pool of pools) {
    if (!poolsById.has(pool.id)) {
      poolsById.set(pool.id, pool);
      if (pool.account_ids.length > 0) {
        poolSummaryById.set(pool.id, summarizePoolCarrier(pool, accountsById));
      }
    }
  }

  return { poolsById, accountsById, poolSummaryById };
}

export function resolveCarrierSummary(
  poolId: string | undefined,
  primaryAccountId: string | undefined,
  pools: AccountPool[],
  accounts: GoogleAccount[],
  index?: CarrierLookupIndex
): CarrierSummary {
  if (index) {
    if (poolId) {
      const cached = index.poolSummaryById.get(poolId);
      if (cached) {
        return cached;
      }
    }
    const primary = primaryAccountId ? index.accountsById.get(primaryAccountId) : undefined;
    return {
      accountCount: 1,
      projectCount: primary ? countDistinctProjects([primary]) : 1,
      isPool: false,
      poolName: '',
    };
  }

  const pool = poolId ? pools.find((p) => p.id === poolId) : undefined;
  if (pool && pool.account_ids.length > 0) {
    return summarizePoolCarrier(pool, buildAccountsByIdMap(accounts));
  }
  const primary = primaryAccountId ? accounts.find((a) => a.id === primaryAccountId) : undefined;
  return {
    accountCount: 1,
    projectCount: primary ? countDistinctProjects([primary]) : 1,
    isPool: false,
    poolName: '',
  };
}
