import { useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../../../api/accounts';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../../stores/appDomainsStore';
import { notify } from '../../../../stores/toastStore';
import type {
  AccountPool,
  GoogleAccount,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';
import { getErrorMessage } from '../../../../utils/error';
import type { SaAuthFormValue, SaDriveRoleOption } from '../../SaAuthModeConfigurator';
import {
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from '../../accountFilters';
import {
  buildPoolGrantPayload,
  getPoolGrantFieldErrors,
  getPoolGrantValidationToast,
  type PoolGrantField,
} from './poolGrantHelpers';

export function usePoolGrantForm({
  pool,
  accounts,
  drives,
}: {
  pool: AccountPool;
  accounts: GoogleAccount[];
  drives: DriveRecord[];
}) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const defaultOrgAccId = useMemo(() => filterOrgGroupAccounts(accounts)[0]?.id || '', [accounts]);
  const defaultDriveAdminId = useMemo(
    () => findDefaultDriveAdminAccount(accounts)?.id || '',
    [accounts]
  );
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const initialDriveIds = useMemo(() => {
    const bound = teamDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
    return bound.length > 0 ? bound : teamDrives.map((d) => d.drive_id);
  }, [teamDrives, pool.id]);

  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>(() =>
    defaultOrgAccId ? 'org_group' : 'direct_sa'
  );
  const [authOrgAccId, setAuthOrgAccId] = useState(defaultOrgAccId);
  const [authGroupEmail, setAuthGroupEmail] = useState('');
  const [authDriveAdminId, setAuthDriveAdminId] = useState(defaultDriveAdminId);
  const [authDriveRole, setAuthDriveRole] = useState<SaDriveRoleOption>('reader');
  const [authDriveIds, setAuthDriveIds] = useState<string[]>(initialDriveIds);
  const [grantBusy, setGrantBusy] = useState(false);
  const [authRunReport, setAuthRunReport] = useState<SaProvisionRunReport | null>(null);
  const [grantSubmitError, setGrantSubmitError] = useState('');
  const grantFieldErrors = useFieldErrors<PoolGrantField>();
  const mountedRef = useRef(true);
  const grantBusyRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const formValue: SaAuthFormValue = {
    authMode,
    orgGroupAccountId: authOrgAccId,
    groupEmail: authGroupEmail,
    driveAdminAccountId: authDriveAdminId,
    driveRole: authDriveRole,
    selectedDriveIds: authDriveIds,
  };

  const handleFormChange = (patch: Partial<SaAuthFormValue>) => {
    if (patch.authMode !== undefined) {
      setAuthMode(patch.authMode);
      grantFieldErrors.clearAll();
      setGrantSubmitError('');
    }
    if (patch.orgGroupAccountId !== undefined) {
      setAuthOrgAccId(patch.orgGroupAccountId);
      grantFieldErrors.clearField('orgGroupAccountId');
    }
    if (patch.groupEmail !== undefined) {
      setAuthGroupEmail(patch.groupEmail);
      grantFieldErrors.clearField('groupEmail');
    }
    if (patch.driveAdminAccountId !== undefined) {
      setAuthDriveAdminId(patch.driveAdminAccountId);
      grantFieldErrors.clearField('driveAdminAccountId');
    }
    if (patch.driveRole !== undefined) {
      setAuthDriveRole(patch.driveRole);
    }
    if (patch.selectedDriveIds !== undefined) {
      setAuthDriveIds(patch.selectedDriveIds);
      grantFieldErrors.clearField('selectedDriveIds');
    }
  };

  const handleRunPoolGrant = async () => {
    if (grantBusyRef.current) return;
    const ok = grantFieldErrors.validate(() => getPoolGrantFieldErrors(formValue));
    if (!ok) {
      const toastMsg = getPoolGrantValidationToast(formValue);
      if (toastMsg) {
        notify('error', toastMsg);
      }
      return;
    }
    grantBusyRef.current = true;
    setGrantSubmitError('');
    setGrantBusy(true);
    setAuthRunReport(null);
    try {
      const res = await accountsApi.runSaProvision(buildPoolGrantPayload(pool.id, formValue));
      if (!mountedRef.current) return;
      setAuthRunReport(res);
      await refreshAccountsDomain();
      if (!mountedRef.current) return;
      notify(
        res.errors.length === 0 ? 'success' : 'info',
        res.errors.length === 0
          ? '号池授权操作完成，并已自动刷新权限缓存'
          : `操作结束，含 ${res.errors.length} 条告警或错误`
      );
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e);
      setGrantSubmitError(msg);
      notify('error', msg);
    } finally {
      grantBusyRef.current = false;
      if (mountedRef.current) {
        setGrantBusy(false);
      }
    }
  };

  return {
    oauthAccounts,
    teamDrives,
    formValue,
    grantBusy,
    authRunReport,
    grantSubmitError,
    fieldErrors: grantFieldErrors.errors,
    handleFormChange,
    handleRunPoolGrant,
  };
}
