import type React from 'react';
import { useEffect, useRef } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import { sanitizeOAuthAuthUrl } from '../../../oauth-studio/oauthSessionSecurity';
import { toSafeHttpUrl } from '../../gcpApiHelpers';
import { buildCustomOAuthScopes } from '../../oauthScopeHelpers';
import { buildEditReauthDraft, buildSaveAccountPayload } from './editAccountHelpers';
import { toReauthSession } from './editAccountStateHelpers';
import type {
  EditAccountBusyAction,
  EditingAccountState,
  EditReauthSessionState,
} from './editAccountTypes';

interface UseEditAccountActionsParams {
  editingAcc: EditingAccountState;
  editingAccRef: React.MutableRefObject<EditingAccountState>;
  defaultOAuthRedirectUri?: string;
  validateName: (validator: () => Partial<Record<'name', string | undefined>>) => boolean;
  setBusy: React.Dispatch<React.SetStateAction<EditAccountBusyAction>>;
  setSubmitError: React.Dispatch<React.SetStateAction<string>>;
  setEditingAcc: React.Dispatch<React.SetStateAction<EditingAccountState>>;
  onReauthSessionChange?: (session: EditReauthSessionState) => void;
  onClearReauthSession?: () => void;
  onClose: () => void;
}

export function useEditAccountActions({
  editingAcc,
  editingAccRef,
  defaultOAuthRedirectUri,
  validateName,
  setBusy,
  setSubmitError,
  setEditingAcc,
  onReauthSessionChange,
  onClearReauthSession,
  onClose,
}: UseEditAccountActionsParams) {
  const mountedRef = useRef(true);
  const inFlightRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const ensureValidAccountName = () => {
    if (
      !validateName(() => ({
        name: !editingAcc.name.trim() ? '请填写账号备注名称' : undefined,
      }))
    ) {
      notify('error', '请填写账号备注名称');
      return false;
    }
    return true;
  };

  const handleSaveEdit = async () => {
    if (inFlightRef.current) return;
    if (!ensureValidAccountName()) return;
    inFlightRef.current = true;
    setSubmitError('');
    setBusy('edit');
    try {
      await accountsApi.saveAccount(buildSaveAccountPayload(editingAcc));
      if (!mountedRef.current) return;
      onClose();
      notify('success', '账号凭证已更新');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e);
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) {
        setBusy('');
      }
    }
  };

  const handleSaveAndGenerateReauth = async () => {
    if (inFlightRef.current) return;
    if (editingAcc.auth_type !== 'oauth') return;
    if (!ensureValidAccountName()) return;
    const scopes = buildCustomOAuthScopes({
      driveScope: editingAcc.driveScope,
      gcpSaBuilder: editingAcc.gcpSaBuilder,
      orgGroupAdmin: editingAcc.orgGroupAdmin,
    });
    if (scopes.length === 0) {
      notify('error', '请至少保留一项 OAuth 授权权限');
      return;
    }
    inFlightRef.current = true;
    setSubmitError('');
    setBusy('edit_reauth');
    try {
      await accountsApi.saveAccount(buildSaveAccountPayload(editingAcc));
      const res = await accountsApi.generateOAuthUrl(
        buildEditReauthDraft(editingAcc, window.location.origin, defaultOAuthRedirectUri)
      );
      if (!mountedRef.current) return;
      const safeUrl = sanitizeOAuthAuthUrl(toSafeHttpUrl(res.url));
      if (!safeUrl) {
        const msg = '生成的授权链接无效，请检查 OAuth 配置后重试';
        setSubmitError(msg);
        notify('error', msg);
        return;
      }
      const nextReauthState = res.state || '';
      const nextState = {
        ...editingAccRef.current,
        reauthUrl: safeUrl,
        reauthState: nextReauthState,
      };
      editingAccRef.current = nextState;
      setEditingAcc(nextState);
      onReauthSessionChange?.(toReauthSession(nextState));
      notify('success', '已保存基础设置并生成重新授权链接，请点击下方链接完成 Google 授权');
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e, '生成重新授权链接失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) {
        setBusy('');
      }
    }
  };

  const handleManualReauthExchange = async () => {
    if (inFlightRef.current) return;
    if (!editingAcc.reauthCallbackInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    inFlightRef.current = true;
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
      if (!mountedRef.current) return;
      onClearReauthSession?.();
      onClose();
      notify('success', `已原位更新账号「${updated.name}」的授权权限与令牌`);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e, '回调换取令牌失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) {
        setBusy('');
      }
    }
  };

  const handleApplyDriveRoles = async () => {
    if (inFlightRef.current) return;
    if (!editingAcc.roleAdminId) {
      notify('error', '请先选择具备共享盘管理权限的管理员账号');
      return;
    }
    if (editingAcc.roleSelectedDriveIds.length === 0) {
      notify('error', '请至少勾选一个目标共享盘');
      return;
    }
    inFlightRef.current = true;
    setSubmitError('');
    setBusy('edit_drive_roles');
    try {
      const res = await accountsApi.updateAccountDriveRoles(
        editingAcc.id,
        editingAcc.roleAdminId,
        editingAcc.roleSelectedDriveIds,
        editingAcc.roleTarget
      );
      if (!mountedRef.current) return;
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
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e, '调整共享盘角色失败');
      setSubmitError(msg);
      notify('error', msg);
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) {
        setBusy('');
      }
    }
  };

  return {
    handleSaveEdit,
    handleSaveAndGenerateReauth,
    handleManualReauthExchange,
    handleApplyDriveRoles,
  };
}
