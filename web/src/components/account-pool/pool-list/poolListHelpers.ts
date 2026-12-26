import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import type { EditingPoolDraft } from '../../accounts/modals/PoolEditorModal';
import { recommendPoolSizing } from '../poolScalePresets';
import type { AccountPoolsController } from '../useAccountPools';

export type PoolTestReport = AccountPoolsController['testReports'][string];

export interface RoleBreakdown {
  roleMgr: number;
  roleCm: number;
  roleContrib: number;
  roleViewer: number;
  roleNoAccess: number;
  roleUnknown: number;
  writableUnlocked: number;
  cloudWritableLocked: number;
}

export interface PoolDriveSelection {
  boundDrives: DriveRecord[];
  selectableDrives: DriveRecord[];
  activeRoleDriveId: string;
  activeRoleDrive: DriveRecord | undefined;
  maxBoundNodes: number;
  poolRec: ReturnType<typeof recommendPoolSizing> | null;
}

export function resolvePoolMembers(
  pool: AccountPool,
  accountMap: Map<string, GoogleAccount>
): GoogleAccount[] {
  const seen = new Set<string>();
  const members: GoogleAccount[] = [];
  for (const aid of pool.account_ids) {
    if (seen.has(aid)) continue;
    seen.add(aid);
    const account = accountMap.get(aid);
    if (account) {
      members.push(account);
    }
  }
  return members;
}

export function countHealthyMembers(
  members: GoogleAccount[],
  healthMap: Map<string, AccountHealthSnapshot>,
  activeDriveId?: string
): number {
  return members.filter((m) => {
    if (m.enabled === false) return false;
    const health = healthMap.get(m.id);
    if (!health) return true;
    const deniedDrives = health.denied_drives ?? [];
    if (activeDriveId) {
      if (deniedDrives.includes(activeDriveId)) return false;
      return health.status === 'healthy' || health.status === 'restricted';
    }
    if (health.status === 'restricted' || deniedDrives.length > 0) return false;
    return health.status === 'healthy';
  }).length;
}

export function resolvePoolDrives(
  pool: AccountPool,
  drives: DriveRecord[],
  selectedDriveId?: string
): PoolDriveSelection {
  const boundDrives = drives.filter((d) => d.pool_id === pool.id);
  const selectableDrives = boundDrives.length > 0 ? boundDrives : drives;
  const activeRoleDriveId = selectedDriveId || selectableDrives[0]?.drive_id || '';
  const activeRoleDrive = drives.find((d) => d.drive_id === activeRoleDriveId);
  const maxBoundNodes = boundDrives.reduce((acc, d) => {
    const nodes =
      typeof d.total_nodes === 'number' && Number.isFinite(d.total_nodes) && d.total_nodes > 0
        ? d.total_nodes
        : 0;
    return Math.max(acc, nodes);
  }, 0);
  const poolRec = maxBoundNodes > 0 ? recommendPoolSizing(maxBoundNodes) : null;

  return {
    boundDrives,
    selectableDrives,
    activeRoleDriveId,
    activeRoleDrive,
    maxBoundNodes,
    poolRec,
  };
}

export function computeRoleBreakdown(
  members: GoogleAccount[],
  activeRoleDriveId: string,
  roleMap: Map<string, AccountDriveRole>
): RoleBreakdown {
  let roleMgr = 0;
  let roleCm = 0;
  let roleContrib = 0;
  let roleViewer = 0;
  let roleNoAccess = 0;
  let roleUnknown = 0;
  let writableUnlocked = 0;
  let cloudWritableLocked = 0;

  for (const m of members) {
    const r = activeRoleDriveId ? roleMap.get(`${m.id}::${activeRoleDriveId}`) : undefined;
    if (!r) {
      roleUnknown++;
    } else {
      if (r.role === 'manager') roleMgr++;
      else if (r.role === 'content_manager') roleCm++;
      else if (r.role === 'contributor') roleContrib++;
      else if (r.role === 'viewer' || r.role === 'commenter') roleViewer++;
      else if (r.role === 'no_access') roleNoAccess++;
      else roleUnknown++;

      if (r.can_trash_move) {
        if (m.enabled !== false && !m.read_only_lock) writableUnlocked++;
        else if (m.read_only_lock) cloudWritableLocked++;
      }
    }
  }

  return {
    roleMgr,
    roleCm,
    roleContrib,
    roleViewer,
    roleNoAccess,
    roleUnknown,
    writableUnlocked,
    cloudWritableLocked,
  };
}

export function buildEditingPoolDraft(pool: AccountPool): EditingPoolDraft {
  return {
    id: pool.id,
    name: pool.name,
    description: pool.description,
    account_ids: [...pool.account_ids],
    strategy: pool.strategy,
    cooldown_base_secs: pool.cooldown_base_secs,
  };
}
