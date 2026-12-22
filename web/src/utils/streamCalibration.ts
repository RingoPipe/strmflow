import type { AccountPool, GoogleAccount } from '../types/accounts';

export interface CarrierSummary {
  accountCount: number;
  projectCount: number;
  isPool: boolean;
  poolName: string;
}

export function extractGcpProjectFromSaEmail(email: string): string | null {
  const m = (email || '')
    .trim()
    .toLowerCase()
    .match(/@([a-z0-9-]+)\.iam\.gserviceaccount\.com$/);
  return m ? m[1] : null;
}

export function countDistinctProjects(accounts: GoogleAccount[]): number {
  const set = new Set<string>();
  for (const a of accounts) {
    if (!a.enabled) continue;
    if (a.auth_type === 'service_account') {
      const pid = (a.sa_project_id || '').trim().toLowerCase();
      if (pid) {
        set.add(`gcp:${pid}`);
      } else {
        const inferred = extractGcpProjectFromSaEmail(a.email);
        set.add(inferred ? `gcp:${inferred}` : `sa:${a.id}`);
      }
    } else {
      const cid = (a.client_id || '').trim();
      set.add(cid ? `oauth:${cid}` : `oauth:${a.id}`);
    }
  }
  return Math.max(1, set.size);
}

export interface CarrierLookupIndex {
  poolsById: Map<string, AccountPool>;
  accountsById: Map<string, GoogleAccount>;
  poolSummaryById: Map<string, CarrierSummary>;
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
  const accountsById = new Map<string, GoogleAccount>();
  for (const account of accounts) {
    if (!accountsById.has(account.id)) {
      accountsById.set(account.id, account);
    }
  }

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
    const accountsById = new Map<string, GoogleAccount>();
    for (const account of accounts) {
      if (!accountsById.has(account.id)) {
        accountsById.set(account.id, account);
      }
    }
    return summarizePoolCarrier(pool, accountsById);
  }
  const primary = primaryAccountId ? accounts.find((a) => a.id === primaryAccountId) : undefined;
  return {
    accountCount: 1,
    projectCount: primary ? countDistinctProjects([primary]) : 1,
    isPool: false,
    poolName: '',
  };
}

// Tree-list streams (`files.list`)
export function recommendedTreeStreamCap(nAccounts: number, nProjects: number): number {
  const n = Math.max(1, nAccounts);
  const p = Math.max(1, nProjects);
  if (n <= 1) return 16;
  return Math.min(512, Math.min(p * 200, Math.max(16, n * 8)));
}

export function hardTreeStreamCap(nAccounts: number): number {
  return nAccounts <= 1 ? 36 : 512;
}

// Metadata download streams (`alt=media`)
export function recommendedMetaDownloadStreamCap(nAccounts: number, nProjects: number): number {
  const n = Math.max(1, nAccounts);
  const p = Math.max(1, nProjects);
  if (n <= 1) return 24;
  return Math.min(256, Math.min(p * 128, Math.max(24, n * 8)));
}

export function hardMetaDownloadStreamCap(nAccounts: number): number {
  return nAccounts <= 1 ? 48 : 320;
}

export function autoMetaDownloadStreams(
  nAccounts: number,
  nProjects: number,
  isLocalMount: boolean,
  capOverride = 0
): number {
  if (isLocalMount) return 4;
  const hard = hardMetaDownloadStreamCap(nAccounts);
  const cap =
    capOverride > 0
      ? Math.max(1, Math.min(capOverride, hard))
      : recommendedMetaDownloadStreamCap(nAccounts, nProjects);
  const base =
    nAccounts <= 1
      ? 16
      : nAccounts <= 10
        ? Math.min(48, nAccounts * 6)
        : Math.min(96, nAccounts * 4);
  return Math.max(1, Math.min(base, cap));
}

// Cloud write / mutation streams (upload / dedupe / FM batch write)
export function recommendedCloudWriteStreamCap(nWritable: number): number {
  if (nWritable <= 1) return 6;
  return Math.min(12, 4 + nWritable * 2);
}

export function hardCloudWriteStreamCap(nWritable: number): number {
  return nWritable <= 1 ? 8 : 16;
}

export function autoCloudWriteStreams(nWritable: number, capOverride = 0): number {
  const hard = hardCloudWriteStreamCap(nWritable);
  const cap =
    capOverride > 0
      ? Math.max(1, Math.min(capOverride, hard))
      : recommendedCloudWriteStreamCap(nWritable);
  const base = nWritable <= 1 ? 4 : nWritable <= 3 ? 6 : 8;
  return Math.max(1, Math.min(base, cap));
}

export function formatPerAccountLoad(streams: number, nAccounts: number): string {
  const n = Math.max(1, nAccounts);
  const ratio = streams / n;
  return Number.isInteger(ratio) ? `${ratio} 流/号` : `${ratio.toFixed(1)} 流/号`;
}
