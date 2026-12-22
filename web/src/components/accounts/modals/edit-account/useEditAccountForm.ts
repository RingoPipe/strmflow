import { useMemo, useRef, useState } from 'react';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import {
  filterOAuthAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
} from '../../accountFilters';
import { buildCustomOAuthScopes, type DriveScopeChoice } from '../../oauthScopeHelpers';
import {
  buildDriveRoleMap,
  createInitialEditingAccountState,
  hasOAuthPermsChanged,
  isEditModalBusy,
  resolveDefaultRoleAdminId,
} from './editAccountHelpers';
import {
  computeEditAccountDirty,
  hasReauthSessionPatchKeys,
  normalizeEditingAccountPatch,
  toReauthSession,
} from './editAccountStateHelpers';
import type {
  EditAccountBusyAction,
  EditAccountModalProps,
  EditingAccountState,
} from './editAccountTypes';
import { useEditAccountActions } from './useEditAccountActions';
import { useLiveAccountReauthSync } from './useLiveAccountReauthSync';

export function useEditAccountForm({
  open,
  defaultOAuthRedirectUri,
  account,
  accounts,
  drives,
  accountDriveRoles,
  reauthSession,
  onReauthSessionChange,
  onClearReauthSession,
  onClose,
}: EditAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const sharedDrives = useMemo(() => filterSharedDrives(drives), [drives]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const driveRoleMap = useMemo(() => buildDriveRoleMap(accountDriveRoles), [accountDriveRoles]);

  const [busy, setBusy] = useState<EditAccountBusyAction>('');
  const [submitError, setSubmitError] = useState('');
  const fieldErrors = useFieldErrors<'name'>();
  const [editingAcc, setEditingAcc] = useState<EditingAccountState>(() => {
    const defaultAdmin = resolveDefaultRoleAdminId(account.id, rwAdminAccounts, oauthAccounts);
    return createInitialEditingAccountState(
      account,
      defaultAdmin,
      window.location.origin,
      defaultOAuthRedirectUri,
      reauthSession
    );
  });

  const editingAccRef = useRef(editingAcc);
  editingAccRef.current = editingAcc;

  const hasActiveReauth = Boolean(editingAcc.reauthUrl || editingAcc.reauthState);

  useLiveAccountReauthSync({
    account,
    open,
    hasActiveReauth,
    editingAccRef,
    setEditingAcc,
    onClearReauthSession,
  });

  const editPermsChanged = hasOAuthPermsChanged(editingAcc);
  const isBusy = isEditModalBusy(busy);
  const defaultRedirectUri =
    defaultOAuthRedirectUri?.trim() || `${window.location.origin}/api/oauth/callback`;
  const hasLiftedActiveReauth = Boolean(hasActiveReauth && onReauthSessionChange);
  const isDirty = computeEditAccountDirty(editingAcc, account, {
    defaultRedirectUri,
    editPermsChanged,
    hasLiftedActiveReauth,
  });

  const selectedScopes = useMemo(
    () =>
      buildCustomOAuthScopes({
        driveScope: editingAcc.driveScope,
        gcpSaBuilder: editingAcc.gcpSaBuilder,
        orgGroupAdmin: editingAcc.orgGroupAdmin,
      }),
    [editingAcc.driveScope, editingAcc.gcpSaBuilder, editingAcc.orgGroupAdmin]
  );

  const patchEditingAcc = (patch: Partial<EditingAccountState>) => {
    if (patch.name !== undefined) {
      fieldErrors.clearField('name');
    }
    if (submitError) setSubmitError('');
    const normalizedPatch = normalizeEditingAccountPatch(patch);
    const next = { ...editingAccRef.current, ...normalizedPatch };
    editingAccRef.current = next;
    setEditingAcc(next);
    if (next.auth_type === 'oauth' && hasReauthSessionPatchKeys(normalizedPatch)) {
      onReauthSessionChange?.(toReauthSession(next));
    }
  };

  const handleSelectDriveScope = (driveScope: DriveScopeChoice) => {
    // Do not mutate `read_only_lock` until Google OAuth re-authorization actually succeeds;
    // the backend OAuth callback atomically updates `read_only_lock` and `oauth_scopes`.
    patchEditingAcc({
      driveScope,
      reauthUrl: '',
      reauthState: '',
    });
  };

  const handleToggleDriveSelection = (driveId: string, checked: boolean) => {
    setEditingAcc((prev) => ({
      ...prev,
      roleSelectedDriveIds: checked
        ? [...prev.roleSelectedDriveIds, driveId]
        : prev.roleSelectedDriveIds.filter((x) => x !== driveId),
    }));
  };

  const handleSelectAllDrives = () => {
    patchEditingAcc({
      roleSelectedDriveIds: sharedDrives.map((d) => d.drive_id),
    });
  };

  const handleClearSelectedDrives = () => {
    patchEditingAcc({ roleSelectedDriveIds: [] });
  };

  const {
    handleSaveEdit,
    handleSaveAndGenerateReauth,
    handleManualReauthExchange,
    handleApplyDriveRoles,
  } = useEditAccountActions({
    editingAcc,
    editingAccRef,
    defaultOAuthRedirectUri,
    validateName: fieldErrors.validate,
    setBusy,
    setSubmitError,
    setEditingAcc,
    onReauthSessionChange,
    onClearReauthSession,
    onClose,
  });

  return {
    oauthAccounts,
    sharedDrives,
    driveRoleMap,
    busy,
    isBusy,
    isDirty,
    submitError,
    fieldErrors: fieldErrors.errors,
    editingAcc,
    editPermsChanged,
    hasNoOAuthScopes: selectedScopes.length === 0,
    patchEditingAcc,
    handleSelectDriveScope,
    handleToggleDriveSelection,
    handleSelectAllDrives,
    handleClearSelectedDrives,
    handleSaveEdit,
    handleSaveAndGenerateReauth,
    handleManualReauthExchange,
    handleApplyDriveRoles,
  };
}
