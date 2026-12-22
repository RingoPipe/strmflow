import { useId, useMemo, useState } from 'react';
import type { GoogleAccount, OAuthAppDraft } from '../types';
import { Plus, ShieldOff } from 'lucide-react';
import { PageHeader } from './ui/PageHeader';
import { Skeleton } from './ui/Status';
import { TabPanel, UnderlineTabs } from './ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from './ui/styles';
import type { DiscoveredDrivesData } from './accounts/modals/DiscoveredDrivesModal';
import type { AddOAuthSessionState } from './accounts/modals/add-account/types';
import type { EditReauthSessionState } from './accounts/modals/edit-account/editAccountTypes';
import { useActiveJobs } from '../stores/activeJobsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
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
  onRefreshConfig,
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
  const [addOAuthSession, setAddOAuthSession] = useState<AddOAuthSessionState | null>(null);
  const [editReauthSession, setEditReauthSession] = useState<EditReauthSessionState | null>(null);
  const [showAuditModal, setShowAuditModal] = useState(false);
  const [directCleanupSas, setDirectCleanupSas] = useState<GoogleAccount[] | null>(null);
  const [editingAccountId, setEditingAccountId] = useState<string | null>(null);
  const [discovered, setDiscovered] = useState<DiscoveredDrivesData | null>(null);

  const editingAccount = useMemo(
    () => (editingAccountId ? (accounts.find((a) => a.id === editingAccountId) ?? null) : null),
    [accounts, editingAccountId]
  );

  const handleOpenEditAccount = (acc: GoogleAccount) => {
    if (editReauthSession && editReauthSession.accountId !== acc.id) {
      setEditReauthSession(null);
    }
    setEditingAccountId(acc.id);
  };

  const listState = useAccountListState(accounts, pools);
  const tabsPrefix = useId();
  const sectionTabLabels: Record<OAuthStudioSectionTab, string> = {
    accounts: '账号列表',
    pools: '号池与调度',
    auto_sa: '全自动 SA 向导',
    import_sa: '批量导入 SA',
  };
  useSubPageTitle(sectionTabLabels[sectionTab]);

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full">
      <PageHeader
        title="账号授权"
        count={accounts.length}
        description={`已绑定 ${accounts.length} 个 Google 授权凭证（OAuth ${listState.oauthAccountsCount} · SA ${listState.saAccountsCount}），支持混编号池并发调度与自动故障冷却`}
        actions={
          sectionTab === 'accounts' ? (
            <>
              <button
                type="button"
                disabled={accounts.length === 0}
                onClick={() => setShowAuditModal(true)}
                className={btnSecondaryCls}
                title="并发检测全部账号令牌状态并清理"
              >
                <ShieldOff className="h-3.5 w-3.5 text-ink-warning" aria-hidden="true" />
                检测无效账号
              </button>
              <button
                type="button"
                onClick={() => {
                  setAddInitialScopeMode(undefined);
                  setShowAddModal(true);
                }}
                className={btnPrimaryCls}
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                添加 OAuth 账号
              </button>
            </>
          ) : undefined
        }
      />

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
                  if (scopeMode && addOAuthSession && addOAuthSession.scope_mode !== scopeMode) {
                    setAddOAuthSession(null);
                  }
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
            onEditAccount={handleOpenEditAccount}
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
          addOAuthSession,
          editReauthSession,
          showAuditModal,
          directCleanupSas,
        }}
        actions={{
          onTriggerJobPoll,
          onCloseDiscovered: () => setDiscovered(null),
          onCloseEdit: () => setEditingAccountId(null),
          onCloseAdd: () => setShowAddModal(false),
          onAddOAuthSessionChange: setAddOAuthSession,
          onClearAddOAuthSession: () => setAddOAuthSession(null),
          onEditReauthSessionChange: setEditReauthSession,
          onClearEditReauthSession: () => setEditReauthSession(null),
          onCloseAudit: () => setShowAuditModal(false),
          onCloseDirectCleanup: () => setDirectCleanupSas(null),
          onDirectCleanupCompleted: async () => {
            listState.clearSaSelection();
            await onRefreshAll();
          },
          onRefreshConfig,
          onRefreshAll,
          notify,
        }}
      />
    </div>
  );
}
