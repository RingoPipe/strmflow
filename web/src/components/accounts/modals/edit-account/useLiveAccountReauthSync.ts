import type React from 'react';
import { useEffect, useRef } from 'react';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import type { GoogleAccount } from '../../../../types/accounts';
import {
  isLiveReauthCompleted,
  reconcileLiveAccountState,
  toLiveAccountSnapshot,
} from './editAccountStateHelpers';
import type { EditingAccountState } from './editAccountTypes';

interface UseLiveAccountReauthSyncParams {
  account: GoogleAccount;
  open?: boolean;
  hasActiveReauth: boolean;
  editingAccRef: React.MutableRefObject<EditingAccountState>;
  setEditingAcc: React.Dispatch<React.SetStateAction<EditingAccountState>>;
  onClearReauthSession?: () => void;
}

export function useLiveAccountReauthSync({
  account,
  open,
  hasActiveReauth,
  editingAccRef,
  setEditingAcc,
  onClearReauthSession,
}: UseLiveAccountReauthSyncParams) {
  const prevLiveAccountRef = useRef(toLiveAccountSnapshot(account));
  const onClearReauthSessionRef = useRef(onClearReauthSession);
  onClearReauthSessionRef.current = onClearReauthSession;

  useEffect(() => {
    const prevLive = prevLiveAccountRef.current;
    if (prevLive.id !== account.id) {
      prevLiveAccountRef.current = toLiveAccountSnapshot(account);
      return;
    }
    const scopesChanged = prevLive.oauth_scopes !== account.oauth_scopes;
    const lockChanged = prevLive.read_only_lock !== account.read_only_lock;
    const emailChanged = prevLive.email !== account.email;
    if (!scopesChanged && !lockChanged && !emailChanged) {
      return;
    }
    prevLiveAccountRef.current = toLiveAccountSnapshot(account);

    const completedReauth = isLiveReauthCompleted(editingAccRef.current, account, scopesChanged);
    setEditingAcc((prev) =>
      reconcileLiveAccountState(prev, { account, scopesChanged, lockChanged })
    );
    if (completedReauth) {
      onClearReauthSessionRef.current?.();
    }
  }, [account, editingAccRef, setEditingAcc]);

  useEffect(() => {
    if (!hasActiveReauth || open === false) {
      return;
    }
    const handleFocus = () => {
      void refreshAccountsDomain();
    };
    window.addEventListener('focus', handleFocus);
    return () => window.removeEventListener('focus', handleFocus);
  }, [hasActiveReauth, open]);
}
