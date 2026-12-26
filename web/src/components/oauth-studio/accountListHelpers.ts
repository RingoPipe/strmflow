import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import { isServiceAccount } from '../accounts/accountFilters';
import type { AccountPageItem, AccountTypeFilter } from './types';

export const ACCOUNT_PAGE_SIZE_OPTIONS = [15, 30, 50, 100] as const;

export function buildPooledAccountIdSet(pools: AccountPool[]): Set<string> {
  const set = new Set<string>();
  pools.forEach((p) => p.account_ids.forEach((id) => set.add(id)));
  return set;
}

export function filterAccountsList(
  accounts: GoogleAccount[],
  options: {
    typeFilter: AccountTypeFilter;
    poolFilter: string;
    search: string;
    pools: AccountPool[];
    pooledAccountIdSet: Set<string>;
  }
): GoogleAccount[] {
  const { typeFilter, poolFilter, search, pools, pooledAccountIdSet } = options;
  const q = search.trim().toLowerCase();
  const targetPool =
    poolFilter !== 'all' && poolFilter !== '__unpooled__'
      ? pools.find((p) => p.id === poolFilter)
      : null;
  const poolSet = targetPool ? new Set(targetPool.account_ids) : null;

  return accounts.filter((acc) => {
    const isSa = isServiceAccount(acc);
    if (typeFilter === 'oauth' && isSa) return false;
    if (typeFilter === 'sa' && !isSa) return false;
    if (poolFilter === '__unpooled__' && pooledAccountIdSet.has(acc.id)) return false;
    if (poolSet && !poolSet.has(acc.id)) return false;
    if (q) {
      const hay = `${acc.name || ''} ${acc.email || ''} ${acc.sa_project_id || ''}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}

export function buildVisiblePageNumbers(
  totalPages: number,
  currentPage: number
): AccountPageItem[] {
  if (totalPages <= 0) return [];
  const items: AccountPageItem[] = [];
  if (totalPages <= 7) {
    for (let i = 1; i <= totalPages; i++) items.push(i);
    return items;
  }
  const safeCurrent = Math.min(Math.max(1, currentPage), totalPages);
  items.push(1);
  const left = Math.max(2, safeCurrent - 1);
  const right = Math.min(totalPages - 1, safeCurrent + 1);
  if (left > 2) items.push('ellipsis');
  for (let i = left; i <= right; i++) items.push(i);
  if (right < totalPages - 1) items.push('ellipsis');
  items.push(totalPages);
  return items;
}

export function buildHealthMap(
  accountHealth: AccountHealthSnapshot[]
): Map<string, AccountHealthSnapshot> {
  const map = new Map<string, AccountHealthSnapshot>();
  accountHealth.forEach((h) => map.set(h.account_id, h));
  return map;
}

export function findPersonalDrive(
  drives: DriveRecord[],
  accountId: string
): DriveRecord | undefined {
  return drives.find((d) => d.drive_id === 'root' && d.account_id === accountId);
}
