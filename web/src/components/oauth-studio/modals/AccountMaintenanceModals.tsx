import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { LazyModalSlot } from '../../ui/LazyModalSlot';
import {
  directSaCleanupModalLoader,
  invalidAccountAuditModalLoader,
  OAUTH_MODAL_CONTEXT_DESCRIPTION,
} from './modalLoaders';
import type { OAuthStudioModalsProps } from './types';

export function AccountMaintenanceModals({ domain, modalState, actions }: OAuthStudioModalsProps) {
  const { accounts, pools, drives, activeJobs } = domain;
  const { showAuditModal, directCleanupSas } = modalState;
  const { onCloseAudit, onCloseDirectCleanup, onDirectCleanupCompleted } = actions;

  return (
    <>
      <LazyModalPresence open={showAuditModal}>
        {(open) => (
          <LazyModalSlot
            loader={invalidAccountAuditModalLoader}
            open={open}
            label="无效账号巡检与清理"
            contextDescription={OAUTH_MODAL_CONTEXT_DESCRIPTION}
            onClose={onCloseAudit}
            render={(InvalidAccountAuditModal) => (
              <InvalidAccountAuditModal
                open={open}
                onClose={onCloseAudit}
                onCleaned={refreshAccountsDomain}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={directCleanupSas && directCleanupSas.length > 0 ? directCleanupSas : null}
      >
        {(selectedSas, open) => (
          <LazyModalSlot
            loader={directSaCleanupModalLoader}
            open={open}
            label="SA 联动清理"
            contextDescription={OAUTH_MODAL_CONTEXT_DESCRIPTION}
            onClose={onCloseDirectCleanup}
            render={(DirectSaCleanupModal) => (
              <DirectSaCleanupModal
                open={open}
                selectedSas={selectedSas}
                accounts={accounts}
                pools={pools}
                drives={drives}
                activeJobs={activeJobs}
                onClose={onCloseDirectCleanup}
                onCleaned={onDirectCleanupCompleted}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
