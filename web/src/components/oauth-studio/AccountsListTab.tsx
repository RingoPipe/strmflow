import { useCallback, useMemo } from 'react';
import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import { Panel } from '../ui/Layout';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { AccountListFilters } from './AccountListFilters';
import { AccountListPagination } from './AccountListPagination';
import { SelectedSaBatchBar } from './SelectedSaBatchBar';
import { buildHealthMap } from './accountListHelpers';
import type { AccountListState } from './useAccountListState';
import { computeAccountHealthStats } from './accounts-list/accountHealthStats';
import { AccountsDesktopTable } from './accounts-list/AccountsDesktopTable';
import { AccountsHealthMetricStrip } from './accounts-list/AccountsHealthMetricStrip';
import { AccountsMobileList } from './accounts-list/AccountsMobileList';
import {
  useAccountListActions,
  type AccountRowActionHandlers,
} from './accounts-list/useAccountListActions';

interface AccountsListTabProps {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  drives: DriveRecord[];
  listState: AccountListState;
  onOpenAddModal: () => void;
  onOpenAuditModal: () => void;
  onEditAccount: (account: GoogleAccount) => void;
  onOpenDirectCleanup: (targets: GoogleAccount[]) => void;
  onDiscoveredDrives: (data: DiscoveredDrivesData) => void;
}

export function AccountsListTab({
  config,
  accounts,
  pools,
  accountHealth,
  drives,
  listState,
  onOpenAddModal: _onOpenAddModal,
  onOpenAuditModal: _onOpenAuditModal,
  onEditAccount,
  onOpenDirectCleanup,
  onDiscoveredDrives,
}: AccountsListTabProps) {
  const healthMap = useMemo(() => buildHealthMap(accountHealth), [accountHealth]);
  const driveNamesById = useMemo(
    () => new Map(drives.map((d) => [d.drive_id, d.drive_name])),
    [drives]
  );

  const {
    busyAccountId,
    handleScanDrives,
    handleResetHealth,
    handleRemovePersonalDrive,
    handleAddPersonalDrive,
    handleDeleteAccount,
  } = useAccountListActions({
    personalDriveAlias: config.google.personal_drive_alias,
    onDiscoveredDrives,
  });

  const handleDirectCleanupSingle = useCallback(
    (target: GoogleAccount) => onOpenDirectCleanup([target]),
    [onOpenDirectCleanup]
  );

  const rowActions = useMemo<AccountRowActionHandlers>(
    () => ({
      busyAccountId,
      onResetHealth: handleResetHealth,
      onScanDrives: handleScanDrives,
      onRemovePersonalDrive: handleRemovePersonalDrive,
      onAddPersonalDrive: handleAddPersonalDrive,
      onEdit: onEditAccount,
      onDirectCleanup: handleDirectCleanupSingle,
      onDelete: handleDeleteAccount,
    }),
    [
      busyAccountId,
      handleResetHealth,
      handleScanDrives,
      handleRemovePersonalDrive,
      handleAddPersonalDrive,
      onEditAccount,
      handleDirectCleanupSingle,
      handleDeleteAccount,
    ]
  );

  const healthStats = useMemo(
    () => computeAccountHealthStats(accounts, healthMap, pools),
    [accounts, healthMap, pools]
  );

  const isMobile = useIsMobile();

  return (
    <div className="space-y-4 min-w-0 w-full max-w-full">
      <AccountsHealthMetricStrip
        totalAccounts={accounts.length}
        oauthAccountsCount={listState.oauthAccountsCount}
        saAccountsCount={listState.saAccountsCount}
        healthStats={healthStats}
      />

      <AccountListFilters
        totalAccountsCount={accounts.length}
        filteredCount={listState.filteredAccounts.length}
        oauthAccountsCount={listState.oauthAccountsCount}
        saAccountsCount={listState.saAccountsCount}
        pools={pools}
        typeFilter={listState.accTypeFilter}
        poolFilter={listState.accPoolFilter}
        search={listState.accSearch}
        onTypeFilterChange={listState.setTypeFilter}
        onPoolFilterChange={listState.setPoolFilter}
        onSearchChange={listState.setSearch}
      />

      <Panel noPad title="已授权账号" count={listState.filteredAccounts.length}>
        {isMobile ? (
          <AccountsMobileList
            totalAccounts={accounts.length}
            listState={listState}
            healthMap={healthMap}
            driveNamesById={driveNamesById}
            drives={drives}
            actions={rowActions}
          />
        ) : (
          <AccountsDesktopTable
            totalAccounts={accounts.length}
            listState={listState}
            healthMap={healthMap}
            driveNamesById={driveNamesById}
            drives={drives}
            actions={rowActions}
          />
        )}

        <AccountListPagination
          totalAccountsCount={accounts.length}
          filteredCount={listState.filteredAccounts.length}
          safePage={listState.safeAccPage}
          totalPages={listState.totalPages}
          pageSize={listState.accPageSize}
          visiblePageNumbers={listState.visiblePageNumbers}
          onPageChange={listState.setPage}
          onPageSizeChange={listState.setPageSize}
        />
      </Panel>

      <SelectedSaBatchBar
        selectedCount={listState.liveSelectedSas.length}
        onOpenCleanup={() => onOpenDirectCleanup(listState.liveSelectedSas)}
        onClearSelection={listState.clearSaSelection}
      />
    </div>
  );
}
