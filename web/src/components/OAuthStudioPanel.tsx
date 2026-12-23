import { useId } from 'react';
import { Plus, ShieldOff } from 'lucide-react';
import { PageHeader } from './ui/PageHeader';
import { UnderlineTabs } from './ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from './ui/styles';
import { useActiveJobs } from '../stores/activeJobsStore';
import { useAccountsDomain, useAppConfig, useDrives } from '../stores/appDomainsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { OAuthStudioModals } from './oauth-studio/OAuthStudioModals';
import { OAuthStudioTabContent } from './oauth-studio/OAuthStudioTabContent';
import { OAUTH_STUDIO_SECTION_TAB_LABELS, buildOAuthStudioTabs } from './oauth-studio/sectionTabs';
import { useAccountListState } from './oauth-studio/useAccountListState';
import { useOAuthStudioState } from './oauth-studio/useOAuthStudioState';
import type { OAuthStudioPanelProps } from './oauth-studio/types';

export type { OAuthStudioPanelProps } from './oauth-studio/types';

export function OAuthStudioPanel({ activeJobs: activeJobsProp }: OAuthStudioPanelProps = {}) {
  const config = useAppConfig();
  const drives = useDrives();
  const { accounts, pools, accountHealth, accountDriveRoles } = useAccountsDomain();
  const storeActiveJobs = useActiveJobs();
  const activeJobs = activeJobsProp ?? storeActiveJobs;
  const listState = useAccountListState(accounts, pools);
  const studio = useOAuthStudioState(accounts, listState.clearSaSelection);
  const tabsPrefix = useId();
  useSubPageTitle(OAUTH_STUDIO_SECTION_TAB_LABELS[studio.sectionTab]);

  if (!config) return null;

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full">
      <PageHeader
        title="账号授权"
        count={accounts.length}
        description={`已绑定 ${accounts.length} 个 Google 授权凭证（OAuth ${listState.oauthAccountsCount} · SA ${listState.saAccountsCount}），支持混编号池并发调度与自动故障冷却`}
        actions={
          studio.sectionTab === 'accounts' ? (
            <>
              <button
                type="button"
                disabled={accounts.length === 0}
                onClick={studio.openAuditModal}
                className={btnSecondaryCls}
                title="并发检测全部账号令牌状态并清理"
              >
                <ShieldOff className="h-3.5 w-3.5 text-ink-warning" aria-hidden="true" />
                检测无效账号
              </button>
              <button
                type="button"
                onClick={() => studio.openAddModal(undefined)}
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
        active={studio.sectionTab}
        onChange={studio.setSectionTab}
        tabs={buildOAuthStudioTabs(accounts.length, pools.length)}
      />

      <OAuthStudioTabContent
        sectionTab={studio.sectionTab}
        tabsPrefix={tabsPrefix}
        config={config}
        accounts={accounts}
        pools={pools}
        accountHealth={accountHealth}
        accountDriveRoles={accountDriveRoles}
        drives={drives}
        activeJobs={activeJobs}
        listState={listState}
        onSectionTabChange={studio.setSectionTab}
        onOpenAddModal={studio.openAddModal}
        onOpenAuditModal={studio.openAuditModal}
        onEditAccount={studio.openEditAccount}
        onOpenDirectCleanup={studio.setDirectCleanupSas}
        onDiscoveredDrives={studio.setDiscovered}
      />

      <OAuthStudioModals
        domain={{
          config,
          accounts,
          pools,
          drives,
          accountDriveRoles,
          activeJobs,
        }}
        modalState={studio.modalState}
        actions={studio.modalActions}
      />
    </div>
  );
}
