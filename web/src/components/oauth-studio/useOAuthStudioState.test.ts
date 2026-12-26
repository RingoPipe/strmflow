import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { makeAccount } from '../../test/fixtures';
import type { GoogleAccount } from '../../types/accounts';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import { useOAuthStudioState } from './useOAuthStudioState';

function makeAddSession(overrides: Partial<AddOAuthSessionState> = {}): AddOAuthSessionState {
  return {
    account_remark: 'Studio OAuth',
    reuse_account_id: '',
    redirect_uri: 'http://127.0.0.1:53682/',
    scope_mode: 'readonly',
    perms: {
      driveScope: 'readonly',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
    },
    oauthState: 'state-add-1',
    callbackUrlInput: '',
    ...overrides,
  };
}

function makeEditSession(overrides: Partial<EditReauthSessionState> = {}): EditReauthSessionState {
  return {
    accountId: 'acc-1',
    driveScope: 'readwrite',
    gcpSaBuilder: false,
    orgGroupAdmin: false,
    reauthRedirectUri: 'http://localhost:8686/api/oauth/callback',
    reauthUrl: 'https://accounts.google.com/o/oauth2/v2/auth',
    reauthState: 'state-edit-1',
    reauthCallbackInput: '',
    showAdvancedReauth: false,
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useOAuthStudioState', () => {
  it('initializes with accounts tab and closed modals', () => {
    const { result } = renderHook(() => useOAuthStudioState([], vi.fn()));

    expect(result.current.sectionTab).toBe('accounts');
    expect(result.current.modalState).toEqual({
      discovered: null,
      editingAccount: null,
      showAddModal: false,
      addInitialScopeMode: undefined,
      addOAuthSession: null,
      editReauthSession: null,
      showAuditModal: false,
      directCleanupSas: null,
    });
  });

  it('preserves addOAuthSession on matching or omitted scopeMode and resets on mismatch', () => {
    const { result } = renderHook(() => useOAuthStudioState([], vi.fn()));
    const session = makeAddSession({ scope_mode: 'readonly' });

    act(() => {
      result.current.modalActions.onAddOAuthSessionChange(session);
      result.current.openAddModal(undefined);
    });
    expect(result.current.modalState.showAddModal).toBe(true);
    expect(result.current.modalState.addOAuthSession).toEqual(session);

    act(() => {
      result.current.modalActions.onCloseAdd();
      result.current.openAddModal('readonly');
    });
    expect(result.current.modalState.addInitialScopeMode).toBe('readonly');
    expect(result.current.modalState.addOAuthSession).toEqual(session);

    act(() => {
      result.current.openAddModal('sa_provision');
    });
    expect(result.current.modalState.addInitialScopeMode).toBe('sa_provision');
    expect(result.current.modalState.addOAuthSession).toBeNull();

    act(() => {
      result.current.modalActions.onAddOAuthSessionChange(session);
      result.current.modalActions.onClearAddOAuthSession();
    });
    expect(result.current.modalState.addOAuthSession).toBeNull();
  });

  it('resolves editingAccount live by ID and resets editReauthSession when switching accounts', () => {
    const acc1 = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const acc2 = makeAccount({ id: 'acc-2', name: 'Secondary OAuth' });
    const session = makeEditSession({ accountId: 'acc-1' });

    const { result, rerender } = renderHook(
      ({ accounts }: { accounts: GoogleAccount[] }) => useOAuthStudioState(accounts, vi.fn()),
      { initialProps: { accounts: [acc1, acc2] } }
    );

    act(() => {
      result.current.openEditAccount(acc1);
      result.current.modalActions.onEditReauthSessionChange(session);
    });
    expect(result.current.modalState.editingAccount).toEqual(acc1);
    expect(result.current.modalState.editReauthSession).toEqual(session);

    // Reopening the same account preserves its reauth session
    act(() => {
      result.current.modalActions.onCloseEdit();
      result.current.openEditAccount(acc1);
    });
    expect(result.current.modalState.editReauthSession).toEqual(session);

    // Live updates from parent accounts array reflect immediately
    const renamedAcc1 = makeAccount({ id: 'acc-1', name: 'Primary OAuth Updated' });
    rerender({ accounts: [renamedAcc1, acc2] });
    expect(result.current.modalState.editingAccount?.name).toBe('Primary OAuth Updated');

    // Switching to another account clears the previous account's reauth session
    act(() => {
      result.current.openEditAccount(acc2);
    });
    expect(result.current.modalState.editingAccount).toEqual(acc2);
    expect(result.current.modalState.editReauthSession).toBeNull();

    // Removing the active account from the list resolves editingAccount to null
    rerender({ accounts: [renamedAcc1] });
    expect(result.current.modalState.editingAccount).toBeNull();

    act(() => {
      result.current.modalActions.onEditReauthSessionChange(session);
      result.current.modalActions.onClearEditReauthSession();
    });
    expect(result.current.modalState.editReauthSession).toBeNull();
  });

  it('manages audit, discovered, and direct cleanup modal states and refreshes on cleanup completion', async () => {
    const clearSaSelection = vi.fn();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const sa = makeAccount({ id: 'sa-1', name: 'sf-sa-01', auth_type: 'service_account' });

    const { result } = renderHook(() => useOAuthStudioState([sa], clearSaSelection));

    act(() => {
      result.current.setSectionTab('pools');
      result.current.openAuditModal();
      result.current.setDiscovered({
        accountId: 'sa-1',
        email: 'sa@example.com',
        shared_drives: [{ id: 'td-1', name: 'Media' }],
      });
      result.current.setDirectCleanupSas([sa]);
    });

    expect(result.current.sectionTab).toBe('pools');
    expect(result.current.modalState.showAuditModal).toBe(true);
    expect(result.current.modalState.discovered?.email).toBe('sa@example.com');
    expect(result.current.modalState.directCleanupSas).toEqual([sa]);

    await act(async () => {
      await result.current.modalActions.onDirectCleanupCompleted();
    });
    expect(clearSaSelection).toHaveBeenCalledTimes(1);
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    act(() => {
      result.current.modalActions.onCloseAudit();
      result.current.modalActions.onCloseDiscovered();
      result.current.modalActions.onCloseDirectCleanup();
    });

    expect(result.current.modalState.showAuditModal).toBe(false);
    expect(result.current.modalState.discovered).toBeNull();
    expect(result.current.modalState.directCleanupSas).toBeNull();
  });

  it('sanitizes unsafe OAuth URLs/states and scrubs editReauthSession when target account is removed', async () => {
    const acc1 = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const clearSaSelection = vi.fn();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);

    const { result, rerender, unmount } = renderHook(
      ({ accounts }: { accounts: GoogleAccount[] }) =>
        useOAuthStudioState(accounts, clearSaSelection),
      { initialProps: { accounts: [acc1] } }
    );

    act(() => {
      result.current.modalActions.onAddOAuthSessionChange(
        makeAddSession({
          redirect_uri: 'javascript:alert(1)',
          oauthState: '  state-clean\r\n ',
        })
      );
      result.current.modalActions.onEditReauthSessionChange(
        makeEditSession({
          accountId: 'acc-1',
          reauthRedirectUri: 'data:text/html,xss',
          reauthUrl: 'http://insecure.example.com/auth',
          reauthState: '\tstate-reauth\n',
        })
      );
    });

    expect(result.current.modalState.addOAuthSession?.redirect_uri).toBe('');
    expect(result.current.modalState.addOAuthSession?.oauthState).toBe('state-clean');
    expect(result.current.modalState.editReauthSession?.reauthRedirectUri).toBe('');
    expect(result.current.modalState.editReauthSession?.reauthUrl).toBe('');
    expect(result.current.modalState.editReauthSession?.reauthState).toBe('state-reauth');

    // Deleting acc-1 scrubs editReauthSession from state.
    rerender({ accounts: [] });
    expect(result.current.modalState.editReauthSession).toBeNull();

    // Unmounting guards onDirectCleanupCompleted from firing stale side effects.
    const onDirectCleanupCompleted = result.current.modalActions.onDirectCleanupCompleted;
    unmount();
    await act(async () => {
      await onDirectCleanupCompleted();
    });
    expect(clearSaSelection).not.toHaveBeenCalled();
    expect(refreshSpy).not.toHaveBeenCalled();
  });

  it('deduplicates concurrent onDirectCleanupCompleted calls and prevents stale editingAccountId from reopening', async () => {
    const acc1 = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const clearSaSelection = vi.fn();
    let resolveRefresh!: () => void;
    const refreshPromise = new Promise<void>((resolve) => {
      resolveRefresh = resolve;
    });
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockReturnValueOnce(refreshPromise);

    const { result, rerender } = renderHook(
      ({ accounts }: { accounts: GoogleAccount[] }) =>
        useOAuthStudioState(accounts, clearSaSelection),
      { initialProps: { accounts: [acc1] } }
    );

    act(() => {
      result.current.openEditAccount(acc1);
    });
    expect(result.current.modalState.editingAccount).toEqual(acc1);

    // Removing acc-1 scrubs editingAccountId so a re-added account with the same ID does not pop open the modal.
    rerender({ accounts: [] });
    expect(result.current.modalState.editingAccount).toBeNull();
    rerender({ accounts: [acc1] });
    expect(result.current.modalState.editingAccount).toBeNull();

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.modalActions.onDirectCleanupCompleted();
      p2 = result.current.modalActions.onDirectCleanupCompleted();
    });
    expect(clearSaSelection).toHaveBeenCalledTimes(1);
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveRefresh();
      await Promise.all([p1, p2]);
    });
  });
});
