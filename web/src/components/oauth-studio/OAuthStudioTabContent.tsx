import { useCallback, useEffect, useRef } from 'react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { ActiveJob } from '../../types/common';
import type { AppConfig, OAuthAppDraft } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from '../ui/LazyChunkBoundary';
import { Skeleton } from '../ui/Status';
import { TabPanel } from '../ui/UnderlineTabs';
import { AccountsListTab } from './AccountsListTab';
import type { OAuthStudioSectionTab } from './types';
import type { AccountListState } from './useAccountListState';

const accountPoolTabLoader = createRetryableLazy(() =>
  import('../AccountPoolTab').then((m) => ({ default: m.AccountPoolTab }))
);
const saAutoProvisionTabLoader = createRetryableLazy(() =>
  import('../SaAutoProvisionTab').then((m) => ({ default: m.SaAutoProvisionTab }))
);
const serviceAccountImportTabLoader = createRetryableLazy(() =>
  import('../accounts/modals/ServiceAccountImportTab').then((m) => ({
    default: m.ServiceAccountImportTab,
  }))
);

function TabLoadingFallback() {
  return (
    <div className="space-y-3 py-4" role="status" aria-busy="true" aria-label="加载中">
      <Skeleton className="h-9 w-64" />
      <Skeleton className="h-36 w-full" />
    </div>
  );
}

interface OAuthStudioTabContentProps {
  sectionTab: OAuthStudioSectionTab;
  tabsPrefix: string;
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles: AccountDriveRole[];
  drives: DriveRecord[];
  activeJobs: ActiveJob[];
  listState: AccountListState;
  onSectionTabChange: (tab: OAuthStudioSectionTab) => void;
  onOpenAddModal: (scopeMode?: OAuthAppDraft['scope_mode']) => void;
  onEditAccount: (acc: GoogleAccount) => void;
  onOpenDirectCleanup: (targets: GoogleAccount[]) => void;
  onDiscoveredDrives: (data: DiscoveredDrivesData) => void;
}

export function OAuthStudioTabContent({
  sectionTab,
  tabsPrefix,
  config,
  accounts,
  pools,
  accountHealth,
  accountDriveRoles,
  drives,
  activeJobs,
  listState,
  onSectionTabChange,
  onOpenAddModal,
  onEditAccount,
  onOpenDirectCleanup,
  onDiscoveredDrives,
}: OAuthStudioTabContentProps) {
  const mountedRef = useRef(true);
  const importRefreshInFlightRef = useRef(false);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleImported = useCallback(async () => {
    if (importRefreshInFlightRef.current) return;
    importRefreshInFlightRef.current = true;
    try {
      await refreshAccountsDomain();
      if (mountedRef.current) {
        onSectionTabChange('pools');
      }
    } finally {
      importRefreshInFlightRef.current = false;
    }
  }, [onSectionTabChange]);

  return (
    <TabPanel
      id={`${tabsPrefix}-panel-${sectionTab}`}
      labelledBy={`${tabsPrefix}-tab-${sectionTab}`}
    >
      {sectionTab === 'pools' && (
        <LazyChunkBoundary
          loader={accountPoolTabLoader}
          label="号池与调度"
          fallback={<TabLoadingFallback />}
          resetKey={sectionTab}
          render={(AccountPoolTab) => (
            <AccountPoolTab
              accounts={accounts}
              pools={pools}
              healthList={accountHealth}
              driveRoles={accountDriveRoles}
              drives={drives}
              activeJobs={activeJobs}
            />
          )}
        />
      )}

      {sectionTab === 'auto_sa' && (
        <LazyChunkBoundary
          loader={saAutoProvisionTabLoader}
          label="全自动 SA 向导"
          fallback={<TabLoadingFallback />}
          resetKey={sectionTab}
          render={(SaAutoProvisionTab) => (
            <SaAutoProvisionTab
              accounts={accounts}
              pools={pools}
              drives={drives}
              onOpenAddOAuth={onOpenAddModal}
            />
          )}
        />
      )}

      {sectionTab === 'import_sa' && (
        <LazyChunkBoundary
          loader={serviceAccountImportTabLoader}
          label="批量导入 SA"
          fallback={<TabLoadingFallback />}
          resetKey={sectionTab}
          render={(ServiceAccountImportTab) => (
            <ServiceAccountImportTab pools={pools} onImported={handleImported} />
          )}
        />
      )}

      {sectionTab === 'accounts' && (
        <AccountsListTab
          config={config}
          accounts={accounts}
          pools={pools}
          accountHealth={accountHealth}
          drives={drives}
          listState={listState}
          onEditAccount={onEditAccount}
          onOpenDirectCleanup={onOpenDirectCleanup}
          onDiscoveredDrives={onDiscoveredDrives}
        />
      )}
    </TabPanel>
  );
}
