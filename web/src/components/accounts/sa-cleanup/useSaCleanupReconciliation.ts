import type React from 'react';
import { useEffect, useRef } from 'react';
import type { OrgGroupBrief, SaCleanupReport } from '../../../types/accounts';
import { reconcileAccountSelection, reconcileDriveSelection } from './saCleanupHelpers';

interface UseSaCleanupReconciliationOptions {
  isPoolMode: boolean;
  poolId?: string;
  oauthAccountIdsKey: string;
  sharedDriveIdsKey: string;
  selectedSaIdsKey: string;
  defaultDriveAdminId: string;
  defaultOrgGroupAdminId: string;
  defaultGcpAccountId: string;
  initialDriveIds: string[];
  orgGroupAdminId: string;
  setDriveAdminIdState: React.Dispatch<React.SetStateAction<string>>;
  setOrgGroupAdminIdState: React.Dispatch<React.SetStateAction<string>>;
  setGcpAccountIdState: React.Dispatch<React.SetStateAction<string>>;
  setSelectedDriveIdsState: React.Dispatch<React.SetStateAction<string[]>>;
  cancelLoadOrgGroups: () => void;
  setOrgGroups: React.Dispatch<React.SetStateAction<OrgGroupBrief[]>>;
  setReport: React.Dispatch<React.SetStateAction<SaCleanupReport | null>>;
}

export function useSaCleanupReconciliation({
  isPoolMode,
  poolId,
  oauthAccountIdsKey,
  sharedDriveIdsKey,
  selectedSaIdsKey,
  defaultDriveAdminId,
  defaultOrgGroupAdminId,
  defaultGcpAccountId,
  initialDriveIds,
  orgGroupAdminId,
  setDriveAdminIdState,
  setOrgGroupAdminIdState,
  setGcpAccountIdState,
  setSelectedDriveIdsState,
  cancelLoadOrgGroups,
  setOrgGroups,
  setReport,
}: UseSaCleanupReconciliationOptions) {
  const orgGroupAdminIdRef = useRef(orgGroupAdminId);
  orgGroupAdminIdRef.current = orgGroupAdminId;

  const prevOauthIdsKeyRef = useRef(oauthAccountIdsKey);
  const prevSharedDriveIdsKeyRef = useRef(sharedDriveIdsKey);
  const prevPoolIdRef = useRef(poolId);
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
    setDriveAdminIdState,
    setOrgGroupAdminIdState,
    setGcpAccountIdState,
  ]);

  // Reconcile selected drives and report when pool, selected SAs, or drives change
  useEffect(() => {
    const poolChanged = isPoolMode && prevPoolIdRef.current !== poolId;
    const selectedSasChanged = !isPoolMode && prevSelectedSaIdsKeyRef.current !== selectedSaIdsKey;
    const prevDriveKey = prevSharedDriveIdsKeyRef.current;

    prevPoolIdRef.current = poolId;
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
  }, [
    isPoolMode,
    poolId,
    selectedSaIdsKey,
    sharedDriveIdsKey,
    initialDriveIds,
    setSelectedDriveIdsState,
    setReport,
  ]);
}
