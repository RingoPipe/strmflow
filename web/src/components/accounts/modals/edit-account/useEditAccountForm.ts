import { useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import {
  filterOAuthAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
} from '../../accountFilters';
import {
  buildCustomOAuthScopes,
  parseAccountOAuthPerms,
  type DriveScopeChoice,
} from '../../oauthScopeHelpers';
import {
  buildDriveRoleMap,
  buildEditReauthDraft,
  buildSaveAccountPayload,
  createInitialEditingAccountState,
  hasOAuthPermsChanged,
  isEditModalBusy,
  resolveDefaultRoleAdminId,
} from './editAccountHelpers';
import type {
  EditAccountBusyAction,
  EditAccountModalProps,
  EditingAccountState,
  EditReauthSessionState,
} from './editAccountTypes';

function toReauthSession(state: EditingAccountState): EditReauthSessionState {
  return {
    accountId: state.id,
    driveScope: state.driveScope,
    gcpSaBuilder: state.gcpSaBuilder,
    orgGroupAdmin: state.orgGroupAdmin,
    reauthRedirectUri: state.reauthRedirectUri,
    reauthUrl: state.reauthUrl,
    reauthState: state.reauthState,
    reauthCallbackInput: state.reauthCallbackInput,
    showAdvancedReauth: state.showAdvancedReauth,
  };
}

const REAUTH_SESSION_KEYS: ReadonlyArray<keyof EditingAccountState> = [
  'driveScope',
  'gcpSaBuilder',
  'orgGroupAdmin',
  'reauthRedirectUri',
  'reauthUrl',
  'reauthState',
  'reauthCallbackInput',
  'showAdvancedReauth',
];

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

  const prevLiveAccountRef = useRef({
    id: account.id,
    oauth_scopes: account.oauth_scopes,
    read_only_lock: account.read_only_lock,
    email: account.email,
  });
  const onClearReauthSessionRef = useRef(onClearReauthSession);
  onClearReauthSessionRef.current = onClearReauthSession;

  useEffect(() => {
    const prevLive = prevLiveAccountRef.current;
    if (prevLive.id !== account.id) {
      prevLiveAccountRef.current = {
        id: account.id,
        oauth_scopes: account.oauth_scopes,
        read_only_lock: account.read_only_lock,
        email: account.email,
      };
      return;
    }
    const scopesChanged = prevLive.oauth_scopes !== account.oauth_scopes;
    const lockChanged = prevLive.read_only_lock !== account.read_only_lock;
    const emailChanged = prevLive.email !== account.email;
    if (!scopesChanged && !lockChanged && !emailChanged) {
      return;
    }
    prevLiveAccountRef.current = {
      id: account.id,
      oauth_scopes: account.oauth_scopes,
      read_only_lock: account.read_only_lock,
      email: account.email,
    };

    const nextPerms = parseAccountOAuthPerms(account);
    const currentEditing = editingAccRef.current;
    const completedReauth =
      scopesChanged &&
      currentEditing.driveScope === nextPerms.driveScope &&
      currentEditing.gcpSaBuilder === nextPerms.gcpSaBuilder &&
      currentEditing.orgGroupAdmin === nextPerms.orgGroupAdmin &&
      Boolean(currentEditing.reauthUrl || currentEditing.reauthState);
    setEditingAcc((prev) => {
      const next: EditingAccountState = {
        ...prev,
        email: account.email || prev.email,
      };
      if (scopesChanged) {
        const hadLocalScopeEdits = hasOAuthPermsChanged(prev);
        next.origDriveScope = nextPerms.driveScope;
        next.origGcpSaBuilder = nextPerms.gcpSaBuilder;
        next.origOrgGroupAdmin = nextPerms.orgGroupAdmin;
        const matchesDesired =
          prev.driveScope === nextPerms.driveScope &&
          prev.gcpSaBuilder === nextPerms.gcpSaBuilder &&
          prev.orgGroupAdmin === nextPerms.orgGroupAdmin;
        if (!hadLocalScopeEdits || matchesDesired) {
          next.driveScope = nextPerms.driveScope;
          next.gcpSaBuilder = nextPerms.gcpSaBuilder;
          next.orgGroupAdmin = nextPerms.orgGroupAdmin;
        }
        if (matchesDesired && (prev.reauthUrl || prev.reauthState)) {
          next.reauthUrl = '';
          next.reauthState = '';
          next.reauthCallbackInput = '';
        }
      }
      if (lockChanged && !prev.readOnlyLockTouched) {
        next.read_only_lock = account.read_only_lock;
      }
      return next;
    });
    if (completedReauth) {
      onClearReauthSessionRef.current?.();
    }
  }, [account]);

  const hasActiveReauth = Boolean(editingAcc.reauthUrl || editingAcc.reauthState);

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

  const editPermsChanged = hasOAuthPermsChanged(editingAcc);
  const isBusy = isEditModalBusy(busy);
  const defaultRedirectUri =
    defaultOAuthRedirectUri?.trim() || `${window.location.origin}/api/oauth/callback`;
  const hasLiftedActiveReauth = Boolean(hasActiveReauth && onReauthSessionChange);
  const hasLocalCredentialEdits =
    editingAcc.name !== account.name ||
    editingAcc.client_id !== '' ||
    editingAcc.client_secret !== '' ||
    editingAcc.refresh_token !== '' ||
    editingAcc.sa_private_key !== '' ||
    editingAcc.qps_limit !== (account.qps_limit ? String(account.qps_limit) : '') ||
    editingAcc.enabled !== (account.enabled !== false) ||
    (editingAcc.readOnlyLockTouched && editingAcc.read_only_lock !== account.read_only_lock);
  const hasUnsavedReauthEdits =
    editingAcc.auth_type === 'oauth' &&
    !hasLiftedActiveReauth &&
    (editPermsChanged ||
      editingAcc.reauthRedirectUri !== defaultRedirectUri ||
      editingAcc.reauthCallbackInput.trim() !== '');
  const hasUnsavedRoleSelection =
    editingAcc.roleSelectedDriveIds.length > 0 && editingAcc.roleResults.length === 0;
  const isDirty = hasLocalCredentialEdits || hasUnsavedReauthEdits || hasUnsavedRoleSelection;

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
    const normalizedPatch: Partial<EditingAccountState> = { ...patch };
    if ('read_only_lock' in patch && patch.readOnlyLockTouched === undefined) {
      normalizedPatch.readOnlyLockTouched = true;
    }
    if ('reauthUrl' in patch && patch.reauthUrl === '' && patch.reauthState === undefined) {
      normalizedPatch.reauthState = '';
    }
    const next = { ...editingAccRef.current, ...normalizedPatch };
    editingAccRef.current = next;
    setEditingAcc(next);
    if (next.auth_type === 'oauth' && REAUTH_SESSION_KEYS.some((key) => key in normalizedPatch)) {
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

  const handleSaveEdit = async () => {
    if (
      !fieldErrors.validate(() => ({
        name: !editingAcc.name.trim() ? '请填写账号备注名称' : undefined,
      }))
    ) {
      notify('error', '请填写账号备注名称');
      return;
    }
    setSubmitError('');
    setBusy('edit');
    try {
      await accountsApi.saveAccount(buildSaveAccountPayload(editingAcc));
      onClose();
      notify('success', '账号凭证已更新');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleSaveAndGenerateReauth = async () => {
    if (editingAcc.auth_type !== 'oauth') return;
    if (
      !fieldErrors.validate(() => ({
        name: !editingAcc.name.trim() ? '请填写账号备注名称' : undefined,
      }))
    ) {
      notify('error', '请填写账号备注名称');
      return;
    }
    const scopes = buildCustomOAuthScopes({
      driveScope: editingAcc.driveScope,
      gcpSaBuilder: editingAcc.gcpSaBuilder,
      orgGroupAdmin: editingAcc.orgGroupAdmin,
    });
    if (scopes.length === 0) {
      notify('error', '请至少保留一项 OAuth 授权权限');
      return;
    }
    setSubmitError('');
    setBusy('edit_reauth');
    try {
      await accountsApi.saveAccount(buildSaveAccountPayload(editingAcc));
      const res = await accountsApi.generateOAuthUrl(
        buildEditReauthDraft(editingAcc, window.location.origin, defaultOAuthRedirectUri)
      );
      const nextReauthState = res.state || '';
      const nextState = {
        ...editingAccRef.current,
        reauthUrl: res.url,
        reauthState: nextReauthState,
      };
      editingAccRef.current = nextState;
      setEditingAcc(nextState);
      onReauthSessionChange?.(toReauthSession(nextState));
      notify('success', '已保存基础设置并生成重新授权链接，请点击下方链接完成 Google 授权');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '生成重新授权链接失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleManualReauthExchange = async () => {
    if (!editingAcc.reauthCallbackInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setSubmitError('');
    setBusy('edit_exchange');
    try {
      const reauthDraft = buildEditReauthDraft(
        editingAcc,
        window.location.origin,
        defaultOAuthRedirectUri
      );
      const updated = editingAcc.reauthState
        ? await accountsApi.exchangeOAuthCode(
            editingAcc.reauthCallbackInput.trim(),
            reauthDraft,
            editingAcc.reauthState
          )
        : await accountsApi.exchangeOAuthCode(editingAcc.reauthCallbackInput.trim(), reauthDraft);
      onClearReauthSession?.();
      onClose();
      notify('success', `已原位更新账号「${updated.name}」的授权权限与令牌`);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '回调换取令牌失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

  const handleApplyDriveRoles = async () => {
    if (!editingAcc.roleAdminId) {
      notify('error', '请先选择具备共享盘管理权限的管理员账号');
      return;
    }
    if (editingAcc.roleSelectedDriveIds.length === 0) {
      notify('error', '请至少勾选一个目标共享盘');
      return;
    }
    setSubmitError('');
    setBusy('edit_drive_roles');
    try {
      const res = await accountsApi.updateAccountDriveRoles(
        editingAcc.id,
        editingAcc.roleAdminId,
        editingAcc.roleSelectedDriveIds,
        editingAcc.roleTarget
      );
      setEditingAcc((prev) => ({ ...prev, roleResults: res.results || [] }));
      const okCnt = (res.results || []).filter((r) => r.ok).length;
      const totalCnt = (res.results || []).length;
      if (okCnt === totalCnt) {
        notify('success', `已完成 ${okCnt}/${totalCnt} 个共享盘的云端角色调整并刷新缓存`);
      } else {
        notify('info', `共享盘角色调整完成：成功 ${okCnt}/${totalCnt}，详见下方逐盘结果`);
      }
      await refreshAccountsDomain();
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '调整共享盘角色失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      setBusy('');
    }
  };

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
