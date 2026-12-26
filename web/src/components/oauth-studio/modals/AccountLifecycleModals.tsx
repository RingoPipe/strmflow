import { useMemo } from 'react';
import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { LazyModalSlot } from '../../ui/LazyModalSlot';
import { sanitizeOAuthConfigForModal } from '../oauthSessionSecurity';
import {
  addAccountModalLoader,
  discoveredDrivesModalLoader,
  editAccountModalLoader,
  OAUTH_MODAL_CONTEXT_DESCRIPTION,
} from './modalLoaders';
import type { OAuthStudioModalsProps } from './types';

export function AccountLifecycleModals({ domain, modalState, actions }: OAuthStudioModalsProps) {
  const { config, accounts, drives, accountDriveRoles } = domain;
  const safeConfig = useMemo(() => sanitizeOAuthConfigForModal(config), [config]);
  const safeDefaultRedirectUri = safeConfig.server.oauth_redirect_uri ?? '';
  const {
    discovered,
    editingAccount,
    showAddModal,
    addInitialScopeMode,
    addOAuthSession,
    editReauthSession,
  } = modalState;
  const {
    onCloseDiscovered,
    onCloseEdit,
    onCloseAdd,
    onAddOAuthSessionChange,
    onClearAddOAuthSession,
    onEditReauthSessionChange,
    onClearEditReauthSession,
  } = actions;

  return (
    <>
      <LazyModalPresence data={discovered}>
        {(activeDiscovered, open) => (
          <LazyModalSlot
            loader={discoveredDrivesModalLoader}
            open={open}
            label="可访问共享盘"
            contextDescription={OAUTH_MODAL_CONTEXT_DESCRIPTION}
            onClose={onCloseDiscovered}
            render={(DiscoveredDrivesModal) => (
              <DiscoveredDrivesModal
                open={open}
                discovered={activeDiscovered}
                drives={drives}
                onClose={onCloseDiscovered}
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
            contextDescription={OAUTH_MODAL_CONTEXT_DESCRIPTION}
            onClose={onCloseEdit}
            render={(EditAccountModal) => (
              <EditAccountModal
                key={activeAccount.id}
                open={open}
                defaultOAuthRedirectUri={safeDefaultRedirectUri}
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
            contextDescription={OAUTH_MODAL_CONTEXT_DESCRIPTION}
            onClose={onCloseAdd}
            render={(AddAccountModal) => (
              <AddAccountModal
                open={open}
                config={safeConfig}
                accounts={accounts}
                initialScopeMode={addInitialScopeMode}
                oauthSession={addOAuthSession}
                onOAuthSessionChange={onAddOAuthSessionChange}
                onClearOAuthSession={onClearAddOAuthSession}
                onClose={onCloseAdd}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
