import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';

export function countWritableAccountsForDrive(
  drv: DriveRecord | undefined,
  pools: AccountPool[],
  accounts: GoogleAccount[]
): number {
  if (!drv) return 1;
  const accountsById = new Map<string, GoogleAccount>();
  for (const account of accounts) {
    if (!accountsById.has(account.id)) {
      accountsById.set(account.id, account);
    }
  }
  const boundPool = drv.pool_id ? pools.find((p) => p.id === drv.pool_id) : undefined;
  if (boundPool) {
    const writableInPool = boundPool.account_ids
      .map((id) => accountsById.get(id))
      .filter((a): a is GoogleAccount => Boolean(a && a.enabled && !a.read_only_lock)).length;
    if (writableInPool > 0) return writableInPool;
  }
  const primary = accountsById.get(drv.account_id);
  return primary && primary.enabled && !primary.read_only_lock ? 1 : 0;
}
