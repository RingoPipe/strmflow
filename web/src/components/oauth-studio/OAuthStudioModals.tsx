import { LazyModalPresence } from '../ui/LazyModalPresence';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  OAuthAppDraft,
} from '../../types';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import type { NotifyFn } from './types';

const addAccountModalLoader = createRetryableLazy(() =>
  import('../accounts/modals/AddAccountModal').then((m) => ({ default: m.AddAccountModal }))
);
const editAccountModalLoader = createRetryableLazy(() =>
  import('../accounts/modals/EditAccountModal').then((m) => ({ default: m.EditAccountModal }))
);
const discoveredDrivesModalLoader = createRetryableLazy(() =>
  import('../accounts/modals/DiscoveredDrivesModal').then((m) => ({
    default: m.DiscoveredDrivesModal,
  }))
);
const invalidAccountAuditModalLoader = createRetryableLazy(() =>
  import('../accounts/maintenance/InvalidAccountAuditModal').then((m) => ({
    default: m.InvalidAccountAuditModal,
  }))
);
const directSaCleanupModalLoader = createRetryableLazy(() =>
  import('../accounts/modals/DirectSaCleanupModal').then((m) => ({
    default: m.DirectSaCleanupModal,
  }))
);

interface OAuthStudioModalsDomain {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  accountDriveRoles: AccountDriveRole[];
  activeJobs: ActiveJob[];
}

interface OAuthStudioModalsState {
  discovered: DiscoveredDrivesData | null;
  editingAccount: GoogleAccount | null;
  showAddModal: boolean;
  addInitialScopeMode?: OAuthAppDraft['scope_mode'];
  addOAuthSession: AddOAuthSessionState | null;
  editReauthSession: EditReauthSessionState | null;
  showAuditModal: boolean;
  directCleanupSas: GoogleAccount[] | null;
}

interface OAuthStudioModalsActions {
  onTriggerJobPoll?: () => void;
  onCloseDiscovered: () => void;
  onCloseEdit: () => void;
  onCloseAdd: () => void;
  onAddOAuthSessionChange: (session: AddOAuthSessionState) => void;
  onClearAddOAuthSession: () => void;
  onEditReauthSessionChange: (session: EditReauthSessionState) => void;
  onClearEditReauthSession: () => void;
  onCloseAudit: () => void;
  onCloseDirectCleanup: () => void;
  onDirectCleanupCompleted: () => Promise<void>;
  onRefreshConfig?: () => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: NotifyFn;
}

interface OAuthStudioModalsProps {
  domain: OAuthStudioModalsDomain;
  modalState: OAuthStudioModalsState;
  actions: OAuthStudioModalsActions;
}

export function OAuthStudioModals({ domain, modalState, actions }: OAuthStudioModalsProps) {
  const { config, accounts, pools, drives, accountDriveRoles, activeJobs } = domain;
  const {
    discovered,
    editingAccount,
    showAddModal,
    addInitialScopeMode,
    addOAuthSession,
    editReauthSession,
    showAuditModal,
    directCleanupSas,
  } = modalState;
  const {
    onTriggerJobPoll,
    onCloseDiscovered,
    onCloseEdit,
    onCloseAdd,
    onAddOAuthSessionChange,
    onClearAddOAuthSession,
    onEditReauthSessionChange,
    onClearEditReauthSession,
    onCloseAudit,
    onCloseDirectCleanup,
    onDirectCleanupCompleted,
    onRefreshConfig,
    onRefreshAll,
    notify,
  } = actions;
  return (
    <>
      <LazyModalPresence data={discovered}>
        {(activeDiscovered, open) => (
          <LazyModalSlot
            loader={discoveredDrivesModalLoader}
            open={open}
            label="可访问共享盘"
            contextDescription="当前账号列表与筛选状态已保留"
            onClose={onCloseDiscovered}
            render={(DiscoveredDrivesModal) => (
              <DiscoveredDrivesModal
                open={open}
                discovered={activeDiscovered}
                drives={drives}
                onClose={onCloseDiscovered}
                onRefreshAll={onRefreshAll}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={editingAccount}>
        {(activeAccount, open) => (
          <LazyModalSlot
            loader={editAccountModalLoader}
            open={open}
            label="编辑账号"
            contextDescription="当前账号列表与筛选状态已保留"
            onClose={onCloseEdit}
            render={(EditAccountModal) => (
              <EditAccountModal
                key={activeAccount.id}
                open={open}
                defaultOAuthRedirectUri={config.server.oauth_redirect_uri}
                account={activeAccount}
                accounts={accounts}
                drives={drives}
                accountDriveRoles={accountDriveRoles}
                reauthSession={
                  editReauthSession?.accountId === activeAccount.id ? editReauthSession : null
                }
                onReauthSessionChange={onEditReauthSessionChange}
                onClearReauthSession={onClearEditReauthSession}
                onClose={onCloseEdit}
                onRefreshAll={onRefreshAll}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={showAddModal}>
        {(open) => (
          <LazyModalSlot
            loader={addAccountModalLoader}
            open={open}
            label="添加 Google 账号凭证"
            contextDescription="当前账号列表与筛选状态已保留"
            onClose={onCloseAdd}
            render={(AddAccountModal) => (
              <AddAccountModal
                open={open}
                config={config}
                accounts={accounts}
                initialScopeMode={addInitialScopeMode}
                oauthSession={addOAuthSession}
                onOAuthSessionChange={onAddOAuthSessionChange}
                onClearOAuthSession={onClearAddOAuthSession}
                onClose={onCloseAdd}
                onRefreshConfig={onRefreshConfig}
                onRefreshAll={onRefreshAll}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={showAuditModal}>
        {(open) => (
          <LazyModalSlot
            loader={invalidAccountAuditModalLoader}
            open={open}
            label="无效账号巡检与清理"
            contextDescription="当前账号列表与筛选状态已保留"
            onClose={onCloseAudit}
            render={(InvalidAccountAuditModal) => (
              <InvalidAccountAuditModal
                open={open}
                onClose={onCloseAudit}
                onCleaned={onRefreshAll}
                notify={notify}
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
            contextDescription="当前账号列表与筛选状态已保留"
            onClose={onCloseDirectCleanup}
            render={(DirectSaCleanupModal) => (
              <DirectSaCleanupModal
                open={open}
                selectedSas={selectedSas}
                accounts={accounts}
                pools={pools}
                drives={drives}
                activeJobs={activeJobs}
                onTriggerJobPoll={onTriggerJobPoll}
                onClose={onCloseDirectCleanup}
                onCleaned={onDirectCleanupCompleted}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
