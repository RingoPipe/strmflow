import { useMemo, useState } from 'react';
import type { GoogleAccount } from '../../types/accounts';
import type { OAuthAppDraft } from '../../types/config';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import type { OAuthStudioSectionTab } from './types';

export function useOAuthStudioState(accounts: GoogleAccount[], clearSaSelection: () => void) {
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

  const openAddModal = (scopeMode?: OAuthAppDraft['scope_mode']) => {
    if (scopeMode && addOAuthSession && addOAuthSession.scope_mode !== scopeMode) {
      setAddOAuthSession(null);
    }
    setAddInitialScopeMode(scopeMode);
    setShowAddModal(true);
  };

  const openEditAccount = (acc: GoogleAccount) => {
    if (editReauthSession && editReauthSession.accountId !== acc.id) {
      setEditReauthSession(null);
    }
    setEditingAccountId(acc.id);
  };

  return {
    sectionTab,
    setSectionTab,
    openAddModal,
    openEditAccount,
    openAuditModal: () => setShowAuditModal(true),
    setDirectCleanupSas,
    setDiscovered,
    modalState: {
      discovered,
      editingAccount,
      showAddModal,
      addInitialScopeMode,
      addOAuthSession,
      editReauthSession,
      showAuditModal,
      directCleanupSas,
    },
    modalActions: {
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
        clearSaSelection();
        await refreshAccountsDomain();
      },
    },
  };
}
