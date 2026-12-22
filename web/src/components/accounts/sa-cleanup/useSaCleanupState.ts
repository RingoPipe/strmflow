import type React from 'react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from '../accountFilters';
import {
  computeAffectedPools,
  computeInitialDriveIds,
  getFreeGroupManageUrl,
  isFreeGoogleGroupEmail,
  reconcileAccountSelection,
  reconcileDriveSelection,
} from './saCleanupHelpers';
import type { SaCleanupFieldKey, SaCleanupFlowLayoutParts, SaCleanupFlowProps } from './types';
import { useSaCleanupExecution } from './useSaCleanupExecution';
import { useSaCleanupGroups } from './useSaCleanupGroups';

export type { SaCleanupFlowLayoutParts, SaCleanupFlowProps };

export function useSaCleanupState({
  targetMode,
  pool,
  selectedSas = [],
  accounts,
  pools = [],
  drives,
  activeJobs = [],
  onCleaned,
  onPoolDeleted,
  onBusyChange,
}: SaCleanupFlowProps) {
  const isPoolMode = targetMode === 'pool';

  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const gcpAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);
  const orgGroupAccounts = useMemo(() => filterOrgGroupAccounts(accounts), [accounts]);
  const defaultDriveAdminId = useMemo(
    () =>
      isPoolMode
        ? findDefaultDriveAdminAccount(accounts)?.id || ''
        : rwAdminAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, accounts, rwAdminAccounts, oauthAccounts]
  );
  const defaultOrgGroupAdminId = useMemo(() => orgGroupAccounts[0]?.id || '', [orgGroupAccounts]);
  const defaultGcpAccountId = useMemo(
    () =>
      isPoolMode ? gcpAccounts[0]?.id || '' : gcpAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, gcpAccounts, oauthAccounts]
  );
  const sharedDrives = useMemo(() => filterSharedDrives(drives, isPoolMode), [drives, isPoolMode]);

  const oauthAccountIdsKey = useMemo(
    () => oauthAccounts.map((a) => a.id).join('\0'),
    [oauthAccounts]
  );
  const sharedDriveIdsKey = useMemo(
    () => sharedDrives.map((d) => d.drive_id).join('\0'),
    [sharedDrives]
  );
  const selectedSaIdsKey = useMemo(() => selectedSas.map((s) => s.id).join('\0'), [selectedSas]);

  const affectedPools = useMemo(
    () => computeAffectedPools(isPoolMode, selectedSas, pools),
    [isPoolMode, selectedSas, pools]
  );

  const initialDriveIds = useMemo(
    () => computeInitialDriveIds(isPoolMode, pool, sharedDrives),
    [isPoolMode, pool, sharedDrives]
  );

  const [revokeDrive, setRevokeDriveState] = useState(true);
  const [driveAdminId, setDriveAdminIdState] = useState(defaultDriveAdminId);
  const [selectedDriveIds, setSelectedDriveIdsState] = useState<string[]>(initialDriveIds);
  const [removeOrgMembers, setRemoveOrgMembersState] = useState(false);
  const [deleteOrgGroup, setDeleteOrgGroupState] = useState(false);
  const [groupEmail, setGroupEmailState] = useState('');
  const [orgGroupAdminId, setOrgGroupAdminIdState] = useState(() => defaultOrgGroupAdminId);
  const orgGroupAdminIdRef = useRef(orgGroupAdminId);
  orgGroupAdminIdRef.current = orgGroupAdminId;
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

  const {
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    cancelLoadOrgGroups,
    freeGroups,
    freeGroupsError,
    handleLoadOrgGroups,
  } = useSaCleanupGroups({ isPoolMode, driveAdminId });

  const isFreeGroupEmailInput = isFreeGoogleGroupEmail(groupEmail);
  const freeGroupManageUrl = useMemo(() => getFreeGroupManageUrl(groupEmail), [groupEmail]);

  const saEmailsText = useMemo(
    () =>
      selectedSas
        .map((s) => s.email)
        .filter(Boolean)
        .join('\n'),
    [selectedSas]
  );

  const {
    busy,
    report,
    setReport,
    resultRef,
    activeJob,
    elapsedSec,
    handlePreview,
    handleExecute,
    handleConfirmPoolExecute,
  } = useSaCleanupExecution({
    isPoolMode,
    pool,
    selectedSas,
    activeJobs,
    revokeDrive,
    driveAdminId,
    selectedDriveIds,
    removeOrgMembers,
    deleteOrgGroup,
    groupEmail,
    isFreeGroupEmailInput,
    orgGroupAdminId,
    deleteGcpSas,
    gcpAccountId,
    deleteLocalSas,
    deletePool,
    validateFields: fieldErrors.validate,
    onCleaned,
    onPoolDeleted,
    onBusyChange,
  });

  const prevOauthIdsKeyRef = useRef(oauthAccountIdsKey);
  const prevSharedDriveIdsKeyRef = useRef(sharedDriveIdsKey);
  const prevPoolIdRef = useRef(pool?.id);
  const prevSelectedSaIdsKeyRef = useRef(selectedSaIdsKey);

  // Reconcile account selections when the accounts prop changes
  useEffect(() => {
    const prevKey = prevOauthIdsKeyRef.current;
    prevOauthIdsKeyRef.current = oauthAccountIdsKey;
    const validIds = new Set(oauthAccountIdsKey ? oauthAccountIdsKey.split('\0') : []);
    const transitionedFromEmpty = prevKey === '' && oauthAccountIdsKey !== '';

    const currentOrgAdminId = orgGroupAdminIdRef.current;
    if (currentOrgAdminId && !validIds.has(currentOrgAdminId)) {
      cancelLoadOrgGroups();
      setOrgGroups([]);
    }

    setDriveAdminIdState((prev) =>
      reconcileAccountSelection(prev, validIds, defaultDriveAdminId, transitionedFromEmpty)
    );
    setOrgGroupAdminIdState((prev) =>
      reconcileAccountSelection(prev, validIds, defaultOrgGroupAdminId, transitionedFromEmpty)
    );
    setGcpAccountIdState((prev) =>
      reconcileAccountSelection(prev, validIds, defaultGcpAccountId, transitionedFromEmpty)
    );
  }, [
    oauthAccountIdsKey,
    defaultDriveAdminId,
    defaultOrgGroupAdminId,
    defaultGcpAccountId,
    cancelLoadOrgGroups,
    setOrgGroups,
  ]);

  // Reconcile selected drives and report when pool, selected SAs, or drives change
  useEffect(() => {
    const poolChanged = isPoolMode && prevPoolIdRef.current !== pool?.id;
    const selectedSasChanged = !isPoolMode && prevSelectedSaIdsKeyRef.current !== selectedSaIdsKey;
    const prevDriveKey = prevSharedDriveIdsKeyRef.current;

    prevPoolIdRef.current = pool?.id;
    prevSelectedSaIdsKeyRef.current = selectedSaIdsKey;
    prevSharedDriveIdsKeyRef.current = sharedDriveIdsKey;

    if (poolChanged) {
      setSelectedDriveIdsState(initialDriveIds);
      setReport(null);
      return;
    }

    if (selectedSasChanged) {
      setReport(null);
    }

    const validDriveIds = new Set(sharedDriveIdsKey ? sharedDriveIdsKey.split('\0') : []);
    const transitionedFromEmpty = prevDriveKey === '' && sharedDriveIdsKey !== '';

    setSelectedDriveIdsState((prev) =>
      reconcileDriveSelection(prev, validDriveIds, initialDriveIds, transitionedFromEmpty)
    );
  }, [isPoolMode, pool?.id, selectedSaIdsKey, sharedDriveIdsKey, initialDriveIds, setReport]);

  const handleOrgGroupAdminChange = useCallback(
    (nextAdminId: string) => {
      cancelLoadOrgGroups();
      setOrgGroupAdminIdState(nextAdminId);
      fieldErrors.clearField('orgGroupAdminId');
      setOrgGroups([]);
      setReport(null);
    },
    [cancelLoadOrgGroups, fieldErrors, setOrgGroups, setReport]
  );

  return {
    isPoolMode,
    pool,
    selectedSas,
    oauthAccounts,
    sharedDrives,
    affectedPools,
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
    handleOrgGroupAdminChange,
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    freeGroups,
    freeGroupsError,
    deleteGcpSas,
    setDeleteGcpSas,
    gcpAccountId,
    setGcpAccountId,
    deleteLocalSas,
    setDeleteLocalSas,
    deletePool,
    setDeletePool,
    busy,
    report,
    setReport,
    resultRef,
    activeJob,
    elapsedSec,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    saEmailsText,
    fieldErrors: fieldErrors.errors,
    handleLoadOrgGroups,
    handlePreview,
    handleExecute,
    handleConfirmPoolExecute,
  };
}

export type SaCleanupController = ReturnType<typeof useSaCleanupState>;
