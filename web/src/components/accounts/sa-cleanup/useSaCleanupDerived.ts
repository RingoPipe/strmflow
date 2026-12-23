import { useMemo } from 'react';
import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from '../accountFilters';
import { computeAffectedPools, computeInitialDriveIds } from './saCleanupHelpers';

interface UseSaCleanupDerivedOptions {
  isPoolMode: boolean;
  pool?: AccountPool;
  selectedSas: GoogleAccount[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
}

export function useSaCleanupDerived({
  isPoolMode,
  pool,
  selectedSas,
  accounts,
  pools,
  drives,
}: UseSaCleanupDerivedOptions) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const gcpAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);
  const orgGroupAccounts = useMemo(() => filterOrgGroupAccounts(accounts), [accounts]);
  const defaultDriveAdminId = useMemo(
    () =>
      isPoolMode
        ? findDefaultDriveAdminAccount(accounts)?.id || ''
        : rwAdminAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, accounts, rwAdminAccounts, oauthAccounts]
  );
  const defaultOrgGroupAdminId = useMemo(() => orgGroupAccounts[0]?.id || '', [orgGroupAccounts]);
  const defaultGcpAccountId = useMemo(
    () =>
      isPoolMode ? gcpAccounts[0]?.id || '' : gcpAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, gcpAccounts, oauthAccounts]
  );
  const sharedDrives = useMemo(() => filterSharedDrives(drives, isPoolMode), [drives, isPoolMode]);

  const oauthAccountIdsKey = useMemo(
    () => oauthAccounts.map((a) => a.id).join('\0'),
    [oauthAccounts]
  );
  const sharedDriveIdsKey = useMemo(
    () => sharedDrives.map((d) => d.drive_id).join('\0'),
    [sharedDrives]
  );
  const selectedSaIdsKey = useMemo(() => selectedSas.map((s) => s.id).join('\0'), [selectedSas]);

  const affectedPools = useMemo(
    () => computeAffectedPools(isPoolMode, selectedSas, pools),
    [isPoolMode, selectedSas, pools]
  );

  const initialDriveIds = useMemo(
    () => computeInitialDriveIds(isPoolMode, pool, sharedDrives),
    [isPoolMode, pool, sharedDrives]
  );

  const saEmailsText = useMemo(
    () =>
      selectedSas
        .map((s) => s.email)
        .filter(Boolean)
        .join('\n'),
    [selectedSas]
  );

  return {
    oauthAccounts,
    sharedDrives,
    defaultDriveAdminId,
    defaultOrgGroupAdminId,
    defaultGcpAccountId,
    oauthAccountIdsKey,
    sharedDriveIdsKey,
    selectedSaIdsKey,
    affectedPools,
    initialDriveIds,
    saEmailsText,
  };
}
