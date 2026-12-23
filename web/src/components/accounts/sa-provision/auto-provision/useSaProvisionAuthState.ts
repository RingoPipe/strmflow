import { useState } from 'react';
import type { GoogleAccount, SaProvisionAuthMode } from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';
import type { SaDriveRoleOption } from '../../SaAuthModeConfigurator';
import { filterOrgGroupAccounts } from '../../accountFilters';
import type { SaProvisionFieldKey } from '../saProvisionHelpers';

interface UseSaProvisionAuthStateParams {
  accounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  clearField: (field: SaProvisionFieldKey) => void;
}

export function useSaProvisionAuthState({
  accounts,
  teamDrives,
  clearField,
}: UseSaProvisionAuthStateParams) {
  const [authMode, setAuthModeState] = useState<SaProvisionAuthMode>('free_group');
  const [orgGroupAccountId, setOrgGroupAccountIdState] = useState<string>(
    () => filterOrgGroupAccounts(accounts)[0]?.id || ''
  );
  const [groupEmail, setGroupEmailState] = useState('');
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);

  // Drive admin is OPTIONAL for org_group / free_group (empty => manual add group to Shared Drive)
  const [driveAdminAccountId, setDriveAdminAccountIdState] = useState('');
  const [selectedDriveIds, setSelectedDriveIdsState] = useState<string[]>(() =>
    teamDrives.map((d) => d.drive_id)
  );
  const [driveRole, setDriveRole] = useState<SaDriveRoleOption>('reader');

  const setAuthMode = (next: SaProvisionAuthMode) => {
    setAuthModeState(next);
    clearField('orgGroupAccountId');
    clearField('groupEmail');
    clearField('driveAdminAccountId');
    clearField('selectedDriveIds');
  };

  const setOrgGroupAccountId = (next: string) => {
    setOrgGroupAccountIdState(next);
    clearField('orgGroupAccountId');
  };

  const setGroupEmail = (next: string) => {
    setGroupEmailState(next);
    clearField('groupEmail');
  };

  const setDriveAdminAccountId = (next: string) => {
    setDriveAdminAccountIdState(next);
    clearField('driveAdminAccountId');
  };

  const setSelectedDriveIds = (next: string[]) => {
    setSelectedDriveIdsState(next);
    clearField('selectedDriveIds');
  };

  return {
    authMode,
    setAuthMode,
    orgGroupAccountId,
    setOrgGroupAccountId,
    groupEmail,
    setGroupEmail,
    groupName,
    setGroupName,
    createGroupIfMissing,
    setCreateGroupIfMissing,
    driveAdminAccountId,
    setDriveAdminAccountId,
    selectedDriveIds,
    setSelectedDriveIds,
    driveRole,
    setDriveRole,
  };
}
