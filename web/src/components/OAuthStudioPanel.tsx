import { useId, useState } from 'react';
import type { GoogleAccount, OAuthAppDraft } from '../types';
import { Skeleton, TabPanel, UnderlineTabs } from './UiPrimitives';
import type { DiscoveredDrivesData } from './accounts/modals/DiscoveredDrivesModal';
import { useActiveJobs } from '../stores/activeJobsStore';
import { AccountsListTab } from './oauth-studio/AccountsListTab';
import { OAuthStudioModals } from './oauth-studio/OAuthStudioModals';
import { useAccountListState } from './oauth-studio/useAccountListState';
import type { OAuthStudioPanelProps, OAuthStudioSectionTab } from './oauth-studio/types';
import { createRetryableLazy } from './shell/retryableLazy';
import { LazyChunkBoundary } from './ui/LazyChunkBoundary';

export type { OAuthStudioPanelProps } from './oauth-studio/types';

const accountPoolTabLoader = createRetryableLazy(() =>
  import('./AccountPoolTab').then((m) => ({ default: m.AccountPoolTab }))
);
const saAutoProvisionTabLoader = createRetryableLazy(() =>
  import('./SaAutoProvisionTab').then((m) => ({ default: m.SaAutoProvisionTab }))
);
const serviceAccountImportTabLoader = createRetryableLazy(() =>
  import('./accounts/modals/ServiceAccountImportTab').then((m) => ({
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

export function OAuthStudioPanel({
  config,
  accounts,
  pools,
  accountHealth,
  accountDriveRoles = [],
  drives,
  activeJobs: activeJobsProp,
  onTriggerJobPoll,
  onSaveConfig: _onSaveConfig,
  onRefreshAll,
  notify,
}: OAuthStudioPanelProps) {
  const storeActiveJobs = useActiveJobs();
  const activeJobs = activeJobsProp ?? storeActiveJobs;
  const [sectionTab, setSectionTab] = useState<OAuthStudioSectionTab>('accounts');
  const [showAddModal, setShowAddModal] = useState(false);
  const [addInitialScopeMode, setAddInitialScopeMode] = useState<
    OAuthAppDraft['scope_mode'] | undefined
  >(undefined);
  const [showAuditModal, setShowAuditModal] = useState(false);
  const [directCleanupSas, setDirectCleanupSas] = useState<GoogleAccount[] | null>(null);
  const [editingAccount, setEditingAccount] = useState<GoogleAccount | null>(null);
  const [discovered, setDiscovered] = useState<DiscoveredDrivesData | null>(null);

  const listState = useAccountListState(accounts, pools);
  const tabsPrefix = useId();

  return (
    <div className="space-y-4">
      <UnderlineTabs
        ariaLabel="账号与号池管理视图"
        idPrefix={tabsPrefix}
        active={sectionTab}
        onChange={setSectionTab}
        tabs={[
          { key: 'accounts', label: '账号列表', count: accounts.length },
          { key: 'pools', label: '号池与调度', count: pools.length },
          { key: 'auto_sa', label: '全自动 SA 向导' },
          { key: 'import_sa', label: '批量导入 SA' },
        ]}
      />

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
                onTriggerJobPoll={onTriggerJobPoll}
                onRefreshAll={onRefreshAll}
                notify={notify}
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
                onOpenAddOAuth={(scopeMode) => {
                  setAddInitialScopeMode(scopeMode);
                  setShowAddModal(true);
                }}
                onRefreshAll={onRefreshAll}
                notify={notify}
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
              <ServiceAccountImportTab
                pools={pools}
                onImported={async () => {
                  await onRefreshAll();
                  setSectionTab('pools');
                }}
                notify={notify}
              />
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
            onOpenAddModal={() => {
              setAddInitialScopeMode(undefined);
              setShowAddModal(true);
            }}
            onOpenAuditModal={() => setShowAuditModal(true)}
            onEditAccount={setEditingAccount}
            onOpenDirectCleanup={setDirectCleanupSas}
            onDiscoveredDrives={setDiscovered}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        )}
      </TabPanel>

      <OAuthStudioModals
        domain={{
          config,
          accounts,
          pools,
          drives,
          accountDriveRoles,
          activeJobs,
        }}
        modalState={{
          discovered,
          editingAccount,
          showAddModal,
          addInitialScopeMode,
          showAuditModal,
          directCleanupSas,
        }}
        actions={{
          onTriggerJobPoll,
          onCloseDiscovered: () => setDiscovered(null),
          onCloseEdit: () => setEditingAccount(null),
          onCloseAdd: () => setShowAddModal(false),
          onCloseAudit: () => setShowAuditModal(false),
          onCloseDirectCleanup: () => setDirectCleanupSas(null),
          onDirectCleanupCompleted: async () => {
            listState.clearSaSelection();
            await onRefreshAll();
          },
          onRefreshAll,
          notify,
        }}
      />
    </div>
  );
}
