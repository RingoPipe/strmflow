import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { GoogleAccount } from '../../types/accounts';
import type { OAuthAppDraft } from '../../types/config';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import { sanitizeAddOAuthSession, sanitizeEditReauthSession } from './oauthSessionSecurity';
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

  const mountedRef = useRef(true);
  const cleanupInFlightRef = useRef(false);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const editingAccount = useMemo(
    () => (editingAccountId ? (accounts.find((a) => a.id === editingAccountId) ?? null) : null),
    [accounts, editingAccountId]
  );

  // Scrub stale modal target and lifted reauth session when their account is removed.
  useEffect(() => {
    if (editingAccountId && !accounts.some((a) => a.id === editingAccountId)) {
      setEditingAccountId(null);
    }
    if (editReauthSession && !accounts.some((a) => a.id === editReauthSession.accountId)) {
      setEditReauthSession(null);
    }
  }, [accounts, editingAccountId, editReauthSession]);

  const openAddModal = useCallback((scopeMode?: OAuthAppDraft['scope_mode']) => {
    if (scopeMode) {
      setAddOAuthSession((prev) => (prev && prev.scope_mode !== scopeMode ? null : prev));
    }
    setAddInitialScopeMode(scopeMode);
    setShowAddModal(true);
  }, []);

  const openEditAccount = useCallback((acc: GoogleAccount) => {
    setEditReauthSession((prev) => (prev && prev.accountId !== acc.id ? null : prev));
    setEditingAccountId(acc.id);
  }, []);

  const openAuditModal = useCallback(() => setShowAuditModal(true), []);

  const handleAddOAuthSessionChange = useCallback((session: AddOAuthSessionState) => {
    setAddOAuthSession(sanitizeAddOAuthSession(session));
  }, []);

  const handleEditReauthSessionChange = useCallback((session: EditReauthSessionState) => {
    setEditReauthSession(sanitizeEditReauthSession(session));
  }, []);

  const onCloseDiscovered = useCallback(() => setDiscovered(null), []);
  const onCloseEdit = useCallback(() => setEditingAccountId(null), []);
  const onCloseAdd = useCallback(() => setShowAddModal(false), []);
  const onClearAddOAuthSession = useCallback(() => setAddOAuthSession(null), []);
  const onClearEditReauthSession = useCallback(() => setEditReauthSession(null), []);
  const onCloseAudit = useCallback(() => setShowAuditModal(false), []);
  const onCloseDirectCleanup = useCallback(() => setDirectCleanupSas(null), []);

  const onDirectCleanupCompleted = useCallback(async () => {
    if (!mountedRef.current || cleanupInFlightRef.current) return;
    cleanupInFlightRef.current = true;
    try {
      clearSaSelection();
      await refreshAccountsDomain();
    } finally {
      cleanupInFlightRef.current = false;
    }
  }, [clearSaSelection]);

  const modalState = useMemo(
    () => ({
      discovered,
      editingAccount,
      showAddModal,
      addInitialScopeMode,
      addOAuthSession,
      editReauthSession,
      showAuditModal,
      directCleanupSas,
    }),
    [
      discovered,
      editingAccount,
      showAddModal,
      addInitialScopeMode,
      addOAuthSession,
      editReauthSession,
      showAuditModal,
      directCleanupSas,
    ]
  );

  const modalActions = useMemo(
    () => ({
      onCloseDiscovered,
      onCloseEdit,
      onCloseAdd,
      onAddOAuthSessionChange: handleAddOAuthSessionChange,
      onClearAddOAuthSession,
      onEditReauthSessionChange: handleEditReauthSessionChange,
      onClearEditReauthSession,
      onCloseAudit,
      onCloseDirectCleanup,
      onDirectCleanupCompleted,
    }),
    [
      onCloseDiscovered,
      onCloseEdit,
      onCloseAdd,
      handleAddOAuthSessionChange,
      onClearAddOAuthSession,
      handleEditReauthSessionChange,
      onClearEditReauthSession,
      onCloseAudit,
      onCloseDirectCleanup,
      onDirectCleanupCompleted,
    ]
  );

  return {
    sectionTab,
    setSectionTab,
    openAddModal,
    openEditAccount,
    openAuditModal,
    setDirectCleanupSas,
    setDiscovered,
    modalState,
    modalActions,
  };
}
