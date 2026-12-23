import type { AccountPool, GoogleAccount } from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';

export function computeAffectedPools(
  isPoolMode: boolean,
  selectedSas: GoogleAccount[],
  pools: AccountPool[]
): AccountPool[] {
  if (isPoolMode) return [];
  const idSet = new Set(selectedSas.map((s) => s.id));
  return pools.filter((p) => p.account_ids.some((id) => idSet.has(id)));
}

export function computeInitialDriveIds(
  isPoolMode: boolean,
  pool: AccountPool | undefined,
  sharedDrives: DriveRecord[]
): string[] {
  if (isPoolMode && pool) {
    const bound = sharedDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
    return bound.length > 0 ? bound : sharedDrives.map((d) => d.drive_id);
  }
  return sharedDrives.map((d) => d.drive_id);
}

export function reconcileAccountSelection(
  prev: string,
  validIds: Set<string>,
  defaultId: string,
  transitionedFromEmpty: boolean
): string {
  if (prev) return validIds.has(prev) ? prev : defaultId;
  return transitionedFromEmpty ? defaultId : prev;
}

export function reconcileDriveSelection(
  prev: string[],
  validDriveIds: Set<string>,
  initialDriveIds: string[],
  transitionedFromEmpty: boolean
): string[] {
  if (prev.length === 0) {
    return transitionedFromEmpty ? initialDriveIds : prev;
  }
  const next = prev.filter((id) => validDriveIds.has(id));
  if (next.length === 0) {
    return initialDriveIds;
  }
  if (next.length === prev.length) {
    return prev;
  }
  return next;
}
