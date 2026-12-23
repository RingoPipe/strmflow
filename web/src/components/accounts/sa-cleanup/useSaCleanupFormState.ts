import type React from 'react';
import { useMemo, useState } from 'react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { getFreeGroupManageUrl, isFreeGoogleGroupEmail } from './saCleanupHelpers';
import type { SaCleanupFieldKey } from './types';

interface UseSaCleanupFormStateOptions {
  isPoolMode: boolean;
  defaultDriveAdminId: string;
  defaultOrgGroupAdminId: string;
  defaultGcpAccountId: string;
  initialDriveIds: string[];
}

export function useSaCleanupFormState({
  isPoolMode,
  defaultDriveAdminId,
  defaultOrgGroupAdminId,
  defaultGcpAccountId,
  initialDriveIds,
}: UseSaCleanupFormStateOptions) {
  const [revokeDrive, setRevokeDriveState] = useState(true);
  const [driveAdminId, setDriveAdminIdState] = useState(defaultDriveAdminId);
  const [selectedDriveIds, setSelectedDriveIdsState] = useState<string[]>(initialDriveIds);
  const [removeOrgMembers, setRemoveOrgMembersState] = useState(false);
  const [deleteOrgGroup, setDeleteOrgGroupState] = useState(false);
  const [groupEmail, setGroupEmailState] = useState('');
  const [orgGroupAdminId, setOrgGroupAdminIdState] = useState(() => defaultOrgGroupAdminId);
  const [deleteGcpSas, setDeleteGcpSasState] = useState(!isPoolMode);
  const [gcpAccountId, setGcpAccountIdState] = useState(() => defaultGcpAccountId);
  const [deleteLocalSas, setDeleteLocalSas] = useState(!isPoolMode);
  const [deletePool, setDeletePool] = useState(false);
  const fieldErrors = useFieldErrors<SaCleanupFieldKey>();

  const setRevokeDrive = (next: boolean) => {
    setRevokeDriveState(next);
    if (!next) {
      fieldErrors.clearField('driveAdminId');
      fieldErrors.clearField('selectedDriveIds');
    }
  };
  const setDriveAdminId = (next: React.SetStateAction<string>) => {
    setDriveAdminIdState(next);
    fieldErrors.clearField('driveAdminId');
  };
  const setSelectedDriveIds = (next: React.SetStateAction<string[]>) => {
    setSelectedDriveIdsState(next);
    fieldErrors.clearField('selectedDriveIds');
  };
  const setRemoveOrgMembers = (next: boolean) => {
    setRemoveOrgMembersState(next);
    if (!next && !deleteOrgGroup) {
      fieldErrors.clearField('orgGroupAdminId');
      fieldErrors.clearField('groupEmail');
    }
  };
  const setDeleteOrgGroup = (next: boolean) => {
    setDeleteOrgGroupState(next);
    if (!next && !removeOrgMembers) {
      fieldErrors.clearField('orgGroupAdminId');
      fieldErrors.clearField('groupEmail');
    }
  };
  const setGroupEmail = (next: string) => {
    setGroupEmailState(next);
    fieldErrors.clearField('groupEmail');
  };
  const setOrgGroupAdminId = (next: React.SetStateAction<string>) => {
    setOrgGroupAdminIdState(next);
    fieldErrors.clearField('orgGroupAdminId');
  };
  const setDeleteGcpSas = (next: boolean) => {
    setDeleteGcpSasState(next);
    if (!next) fieldErrors.clearField('gcpAccountId');
  };
  const setGcpAccountId = (next: React.SetStateAction<string>) => {
    setGcpAccountIdState(next);
    fieldErrors.clearField('gcpAccountId');
  };

  const isFreeGroupEmailInput = isFreeGoogleGroupEmail(groupEmail);
  const freeGroupManageUrl = useMemo(() => getFreeGroupManageUrl(groupEmail), [groupEmail]);

  return {
    state: {
      revokeDrive,
      setRevokeDrive,
      driveAdminId,
      setDriveAdminId,
      selectedDriveIds,
      setSelectedDriveIds,
      removeOrgMembers,
      setRemoveOrgMembers,
      deleteOrgGroup,
      setDeleteOrgGroup,
      groupEmail,
      setGroupEmail,
      orgGroupAdminId,
      setOrgGroupAdminId,
      deleteGcpSas,
      setDeleteGcpSas,
      gcpAccountId,
      setGcpAccountId,
      deleteLocalSas,
      setDeleteLocalSas,
      deletePool,
      setDeletePool,
      isFreeGroupEmailInput,
      freeGroupManageUrl,
    },
    rawSetters: {
      setDriveAdminIdState,
      setSelectedDriveIdsState,
      setOrgGroupAdminIdState,
      setGcpAccountIdState,
    },
    fieldErrors,
  };
}
