import { useCallback, useMemo, useState } from 'react';
import type { AccountPool, GoogleAccount } from '../../types/accounts';
import {
  filterOAuthAccounts,
  filterServiceAccounts,
  isServiceAccount,
} from '../accounts/accountFilters';
import {
  buildPooledAccountIdSet,
  buildVisiblePageNumbers,
  filterAccountsList,
} from './accountListHelpers';
import type { AccountPageItem, AccountTypeFilter } from './types';

export interface AccountListState {
  oauthAccountsCount: number;
  saAccountsCount: number;
  accTypeFilter: AccountTypeFilter;
  accPoolFilter: string;
  accSearch: string;
  accPageSize: number;
  safeAccPage: number;
  totalPages: number;
  filteredAccounts: GoogleAccount[];
  pagedAccounts: GoogleAccount[];
  visiblePageNumbers: AccountPageItem[];
  selectedSaIds: string[];
  liveSelectedSas: GoogleAccount[];
  pagedSaIds: string[];
  allPagedSasChecked: boolean;
  somePagedSasChecked?: boolean;
  setTypeFilter: (next: AccountTypeFilter) => void;
  setPoolFilter: (next: string) => void;
  setSearch: (next: string) => void;
  setPage: (next: number | ((prev: number) => number)) => void;
  setPageSize: (next: number) => void;
  resetFilters: () => void;
  toggleAllPagedSas: (checked: boolean) => void;
  toggleSaSelection: (accountId: string, checked: boolean) => void;
  clearSaSelection: () => void;
}

export function useAccountListState(
  accounts: GoogleAccount[],
  pools: AccountPool[]
): AccountListState {
  const [selectedSaIds, setSelectedSaIds] = useState<string[]>([]);
  const [accTypeFilter, setAccTypeFilter] = useState<AccountTypeFilter>('all');
  const [accPoolFilter, setAccPoolFilter] = useState<string>('all');
  const [accSearch, setAccSearch] = useState('');
  const [accPage, setAccPage] = useState(1);
  const [accPageSize, setAccPageSize] = useState(15);

  const oauthAccountsCount = useMemo(() => filterOAuthAccounts(accounts).length, [accounts]);
  const saAccountsCount = useMemo(() => filterServiceAccounts(accounts).length, [accounts]);

  const pooledAccountIdSet = useMemo(() => buildPooledAccountIdSet(pools), [pools]);

  const effectivePoolFilter = useMemo(() => {
    if (accPoolFilter === 'all' || accPoolFilter === '__unpooled__') return accPoolFilter;
    return pools.some((p) => p.id === accPoolFilter) ? accPoolFilter : 'all';
  }, [accPoolFilter, pools]);

  const filteredAccounts = useMemo(
    () =>
      filterAccountsList(accounts, {
        typeFilter: accTypeFilter,
        poolFilter: effectivePoolFilter,
        search: accSearch,
        pools,
        pooledAccountIdSet,
      }),
    [accounts, accTypeFilter, effectivePoolFilter, accSearch, pools, pooledAccountIdSet]
  );

  const totalPages = Math.max(1, Math.ceil(filteredAccounts.length / accPageSize));
  const normalizedAccPage = Number.isFinite(accPage) ? Math.floor(accPage) : 1;
  const safeAccPage = Math.min(Math.max(1, normalizedAccPage), totalPages);

  const pagedAccounts = useMemo(() => {
    const start = (safeAccPage - 1) * accPageSize;
    return filteredAccounts.slice(start, start + accPageSize);
  }, [filteredAccounts, safeAccPage, accPageSize]);

  const selectedSaIdSet = useMemo(() => new Set(selectedSaIds), [selectedSaIds]);

  const liveSelectedSas = useMemo(
    () => accounts.filter((a) => isServiceAccount(a) && selectedSaIdSet.has(a.id)),
    [accounts, selectedSaIdSet]
  );

  const pagedSaIds = useMemo(
    () => pagedAccounts.filter(isServiceAccount).map((a) => a.id),
    [pagedAccounts]
  );

  const allPagedSasChecked =
    pagedSaIds.length > 0 && pagedSaIds.every((id) => selectedSaIdSet.has(id));
  const somePagedSasChecked =
    !allPagedSasChecked && pagedSaIds.some((id) => selectedSaIdSet.has(id));

  const visiblePageNumbers = useMemo(
    () => buildVisiblePageNumbers(totalPages, safeAccPage),
    [totalPages, safeAccPage]
  );

  const setTypeFilter = useCallback((next: AccountTypeFilter) => {
    setAccTypeFilter(next);
    setAccPage(1);
  }, []);

  const setPoolFilter = useCallback((next: string) => {
    setAccPoolFilter(next);
    setAccPage(1);
  }, []);

  const setSearch = useCallback((next: string) => {
    setAccSearch(next);
    setAccPage(1);
  }, []);

  const setPageSize = useCallback((next: number) => {
    const safeSize = Number.isFinite(next) ? Math.max(1, Math.floor(next)) : 15;
    setAccPageSize(safeSize);
    setAccPage(1);
  }, []);

  const resetFilters = useCallback(() => {
    setAccTypeFilter('all');
    setAccPoolFilter('all');
    setAccSearch('');
    setAccPage(1);
  }, []);

  const toggleAllPagedSas = useCallback(
    (checked: boolean) => {
      if (checked) {
        setSelectedSaIds((prev) => Array.from(new Set([...prev, ...pagedSaIds])));
      } else {
        const drop = new Set(pagedSaIds);
        setSelectedSaIds((prev) => prev.filter((id) => !drop.has(id)));
      }
    },
    [pagedSaIds]
  );

  const toggleSaSelection = useCallback((accountId: string, checked: boolean) => {
    if (checked) {
      setSelectedSaIds((prev) => (prev.includes(accountId) ? prev : [...prev, accountId]));
    } else {
      setSelectedSaIds((prev) => prev.filter((id) => id !== accountId));
    }
  }, []);

  const clearSaSelection = useCallback(() => {
    setSelectedSaIds([]);
  }, []);

  return {
    oauthAccountsCount,
    saAccountsCount,
    accTypeFilter,
    accPoolFilter: effectivePoolFilter,
    accSearch,
    accPageSize,
    safeAccPage,
    totalPages,
    filteredAccounts,
    pagedAccounts,
    visiblePageNumbers,
    selectedSaIds,
    liveSelectedSas,
    pagedSaIds,
    allPagedSasChecked,
    somePagedSasChecked,
    setTypeFilter,
    setPoolFilter,
    setSearch,
    setPage: setAccPage,
    setPageSize,
    resetFilters,
    toggleAllPagedSas,
    toggleSaSelection,
    clearSaSelection,
  };
}
