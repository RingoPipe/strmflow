import { useMemo, useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { getErrorMessage } from '../../../../utils/error';
import {
  filterOAuthAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
} from '../../accountFilters';
import { buildCustomOAuthScopes, type DriveScopeChoice } from '../../oauthScopeHelpers';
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
} from './editAccountTypes';

export function useEditAccountForm({
  defaultOAuthRedirectUri,
  account,
  accounts,
  drives,
  accountDriveRoles,
  onClose,
  onRefreshAll,
  notify,
}: EditAccountModalProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const sharedDrives = useMemo(() => filterSharedDrives(drives), [drives]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const driveRoleMap = useMemo(() => buildDriveRoleMap(accountDriveRoles), [accountDriveRoles]);

  const [busy, setBusy] = useState<EditAccountBusyAction>('');
  const [editingAcc, setEditingAcc] = useState<EditingAccountState>(() => {
    const defaultAdmin = resolveDefaultRoleAdminId(account.id, rwAdminAccounts, oauthAccounts);
    return createInitialEditingAccountState(
      account,
      defaultAdmin,
      window.location.origin,
      defaultOAuthRedirectUri
    );
  });

  const editPermsChanged = hasOAuthPermsChanged(editingAcc);
  const isBusy = isEditModalBusy(busy);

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
    setEditingAcc((prev) => ({ ...prev, ...patch }));
  };

  const handleSelectDriveScope = (driveScope: DriveScopeChoice) => {
    // Do not mutate `read_only_lock` until Google OAuth re-authorization actually succeeds;
    // the backend OAuth callback atomically updates `read_only_lock` and `oauth_scopes`.
    patchEditingAcc({
      driveScope,
      reauthUrl: '',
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
    if (!editingAcc.name.trim()) {
      notify('error', '请填写账号备注名称');
      return;
    }
    setBusy('edit');
    try {
      const savePayload = buildSaveAccountPayload(editingAcc);
      // Keep the existing `read_only_lock` intact until the new OAuth callback completes so
      // closing the modal before authorizing never displays a fake permission change.
      await accountsApi.saveAccount({
        ...savePayload,
        read_only_lock: account.read_only_lock,
      });
      onClose();
      notify('success', '账号凭证已更新');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleSaveAndGenerateReauth = async () => {
    if (editingAcc.auth_type !== 'oauth') return;
    if (!editingAcc.name.trim()) {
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
    setBusy('edit_reauth');
    try {
      const savePayload = buildSaveAccountPayload(editingAcc);
      // Keep the existing `read_only_lock` intact until the new OAuth callback completes so
      // closing the modal before authorizing never displays a fake permission change.
      await accountsApi.saveAccount({
        ...savePayload,
        read_only_lock: account.read_only_lock,
      });
      const res = await accountsApi.generateOAuthUrl(
        buildEditReauthDraft(editingAcc, window.location.origin, defaultOAuthRedirectUri)
      );
      setEditingAcc((prev) => ({ ...prev, reauthUrl: res.url }));
      notify('success', '已保存基础设置并生成重新授权链接，请点击下方链接完成 Google 授权');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '生成重新授权链接失败'));
    } finally {
      setBusy('');
    }
  };

  const handleManualReauthExchange = async () => {
    if (!editingAcc.reauthCallbackInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('edit_exchange');
    try {
      const updated = await accountsApi.exchangeOAuthCode(
        editingAcc.reauthCallbackInput.trim(),
        buildEditReauthDraft(editingAcc, window.location.origin, defaultOAuthRedirectUri)
      );
      onClose();
      notify('success', `已原位更新账号「${updated.name}」的授权权限与令牌`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '回调换取令牌失败'));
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
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '调整共享盘角色失败'));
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
