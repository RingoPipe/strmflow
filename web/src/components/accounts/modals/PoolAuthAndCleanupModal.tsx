import { useId, useState } from 'react';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import { Modal } from '../../ui/Modal';
import { TabPanel, UnderlineTabs } from '../../ui/UnderlineTabs';
import { btnSecondaryCls } from '../../ui/styles';
import { SaCleanupFlow } from '../SaCleanupFlow';
import { PoolGrantTab } from './pool-auth-cleanup/PoolGrantTab';
import { usePoolGrantForm } from './pool-auth-cleanup/usePoolGrantForm';

export function PoolAuthAndCleanupModal({
  open = true,
  pool,
  initialTab = 'grant',
  accounts,
  drives,
  activeJobs = [],
  onClose,
}: {
  open?: boolean;
  pool: AccountPool;
  initialTab?: 'grant' | 'cleanup';
  accounts: GoogleAccount[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onClose: () => void;
}) {
  const [tab, setTab] = useState<'grant' | 'cleanup'>(initialTab);
  const [cleanupBusy, setCleanupBusy] = useState(false);

  const {
    oauthAccounts,
    teamDrives,
    formValue,
    grantBusy,
    authRunReport,
    grantSubmitError,
    fieldErrors,
    handleFormChange,
    handleRunPoolGrant,
  } = usePoolGrantForm({ pool, accounts, drives });

  const busy = grantBusy || cleanupBusy;
  const tabsPrefix = useId();

  return (
    <Modal
      open={open}
      title={`号池授权与清理 · ${pool.name}`}
      widthCls="max-w-5xl"
      heightCls="sm:sf-modal-h-640"
      busy={busy}
      error={tab === 'grant' && grantSubmitError ? grantSubmitError : undefined}
      subheader={
        <UnderlineTabs
          ariaLabel="号池授权与清理视图"
          idPrefix={tabsPrefix}
          active={tab}
          onChange={(next) => {
            if (!busy) setTab(next);
          }}
          tabs={[
            { key: 'grant', label: '批量授权（3 模式）' },
            { key: 'cleanup', label: '安全清理（授权 / 群组 / SA / 本地）' },
          ]}
        />
      }
      onClose={() => !busy && onClose()}
      footer={
        <button type="button" disabled={busy} onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <div className="space-y-4">
        <TabPanel id={`${tabsPrefix}-panel-${tab}`} labelledBy={`${tabsPrefix}-tab-${tab}`}>
          {tab === 'grant' ? (
            <PoolGrantTab
              oauthAccounts={oauthAccounts}
              teamDrives={teamDrives}
              formValue={formValue}
              fieldErrors={fieldErrors}
              busy={busy}
              grantBusy={grantBusy}
              authRunReport={authRunReport}
              onFormChange={handleFormChange}
              onSubmit={() => void handleRunPoolGrant()}
            />
          ) : (
            <SaCleanupFlow
              targetMode="pool"
              pool={pool}
              accounts={accounts}
              drives={drives}
              activeJobs={activeJobs}
              onCleaned={refreshAccountsDomain}
              onPoolDeleted={onClose}
              onBusyChange={setCleanupBusy}
            />
          )}
        </TabPanel>
      </div>
    </Modal>
  );
}
