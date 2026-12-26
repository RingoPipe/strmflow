import { describe, expect, it } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  GoogleAccount,
} from '../../../types/accounts';
import {
  buildEditingPoolDraft,
  computeRoleBreakdown,
  countHealthyMembers,
  resolvePoolDrives,
  resolvePoolMembers,
} from './poolListHelpers';

function makeHealth(
  accountId: string,
  overrides: Partial<AccountHealthSnapshot> = {}
): AccountHealthSnapshot {
  return {
    account_id: accountId,
    status: 'healthy',
    inflight: 0,
    total_requests: 10,
    total_errors: 0,
    avg_latency_ms: 42,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    denied_drives: [],
    ...overrides,
  };
}

function makeRole(
  accountId: string,
  driveId: string,
  overrides: Partial<AccountDriveRole> = {}
): AccountDriveRole {
  return {
    account_id: accountId,
    drive_id: driveId,
    role: 'viewer',
    can_read: true,
    can_upload: false,
    can_trash_move: false,
    error: '',
    checked_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

describe('poolListHelpers', () => {
  it('resolves pool members and drops dangling account IDs', () => {
    const a1 = makeAccount({ id: 'a1', name: 'A1' });
    const a2 = makeAccount({ id: 'a2', name: 'A2' });
    const pool = makePool({ account_ids: ['a1', 'missing-id', 'a2'] });
    const accountMap = new Map<string, GoogleAccount>([
      ['a1', a1],
      ['a2', a2],
    ]);

    expect(resolvePoolMembers(pool, accountMap)).toEqual([a1, a2]);
  });

  it('counts healthy enabled members accurately', () => {
    const members = [
      makeAccount({ id: 'a1', enabled: true }),
      makeAccount({ id: 'a2', enabled: false }),
      makeAccount({ id: 'a3', enabled: true }),
      makeAccount({ id: 'a4', enabled: true }),
    ];
    const healthMap = new Map<string, AccountHealthSnapshot>([
      // a1 omitted -> defaults to healthy
      ['a2', makeHealth('a2', { status: 'healthy' })],
      ['a3', makeHealth('a3', { status: 'cooling', cooldown_remaining_secs: 30 })],
      ['a4', makeHealth('a4', { status: 'dead', dead_reason: 'revoked' })],
    ]);

    expect(countHealthyMembers(members, healthMap)).toBe(1);
  });

  it('excludes restricted members generally and per activeDriveId in countHealthyMembers', () => {
    const members = [
      makeAccount({ id: 'a1', enabled: true }),
      makeAccount({ id: 'a2', enabled: true }),
      makeAccount({ id: 'a3', enabled: true }),
    ];
    const healthMap = new Map<string, AccountHealthSnapshot>([
      ['a1', makeHealth('a1', { status: 'healthy', denied_drives: [] })],
      ['a2', makeHealth('a2', { status: 'restricted', denied_drives: ['drv-1'] })],
      ['a3', makeHealth('a3', { status: 'cooling', cooldown_remaining_secs: 15 })],
    ]);

    expect(countHealthyMembers(members, healthMap)).toBe(1);
    expect(countHealthyMembers(members, healthMap, 'drv-1')).toBe(1);
    expect(countHealthyMembers(members, healthMap, 'drv-2')).toBe(2);
  });

  it('selects bound drives over unbound drives and computes maxBoundNodes + poolRec', () => {
    const pool = makePool({ id: 'pool-1' });
    const d1 = makeDrive({
      drive_id: 'd1',
      drive_name: 'Unbound',
      pool_id: undefined,
      total_nodes: 900_000,
    });
    const d2 = makeDrive({
      drive_id: 'd2',
      drive_name: 'Bound Small',
      pool_id: 'pool-1',
      total_nodes: 12_000,
    });
    const d3 = makeDrive({
      drive_id: 'd3',
      drive_name: 'Bound Large',
      pool_id: 'pool-1',
      total_nodes: 250_000,
    });

    const sel = resolvePoolDrives(pool, [d1, d2, d3]);
    expect(sel.boundDrives.map((d) => d.drive_id)).toEqual(['d2', 'd3']);
    expect(sel.selectableDrives.map((d) => d.drive_id)).toEqual(['d2', 'd3']);
    expect(sel.activeRoleDriveId).toBe('d2');
    expect(sel.activeRoleDrive).toEqual(d2);
    expect(sel.maxBoundNodes).toBe(250_000);
    expect(sel.poolRec?.preset.key).toBe('medium_large');

    const explicitSel = resolvePoolDrives(pool, [d1, d2, d3], 'd3');
    expect(explicitSel.activeRoleDriveId).toBe('d3');
    expect(explicitSel.activeRoleDrive).toEqual(d3);
  });

  it('falls back to all drives when no drive is bound to the pool', () => {
    const pool = makePool({ id: 'pool-unbound' });
    const d1 = makeDrive({ drive_id: 'd1', pool_id: 'other-pool', total_nodes: 50_000 });

    const sel = resolvePoolDrives(pool, [d1]);
    expect(sel.boundDrives).toEqual([]);
    expect(sel.selectableDrives).toEqual([d1]);
    expect(sel.activeRoleDriveId).toBe('d1');
    expect(sel.maxBoundNodes).toBe(0);
    expect(sel.poolRec).toBeNull();
  });

  it('computes role breakdown including writableUnlocked and cloudWritableLocked', () => {
    const members = [
      makeAccount({ id: 'm1', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'm2', enabled: true, read_only_lock: true }),
      makeAccount({ id: 'm3', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'm4', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'm5', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'm6', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'm7', enabled: true, read_only_lock: false }),
    ];

    const roleMap = new Map<string, AccountDriveRole>([
      ['m1::d1', makeRole('m1', 'd1', { role: 'manager', can_trash_move: true })],
      ['m2::d1', makeRole('m2', 'd1', { role: 'content_manager', can_trash_move: true })],
      ['m3::d1', makeRole('m3', 'd1', { role: 'contributor', can_trash_move: false })],
      ['m4::d1', makeRole('m4', 'd1', { role: 'viewer', can_trash_move: false })],
      ['m5::d1', makeRole('m5', 'd1', { role: 'commenter', can_trash_move: false })],
      ['m6::d1', makeRole('m6', 'd1', { role: 'no_access', can_read: false })],
      // m7 has no entry -> unknown
    ]);

    expect(computeRoleBreakdown(members, 'd1', roleMap)).toEqual({
      roleMgr: 1,
      roleCm: 1,
      roleContrib: 1,
      roleViewer: 2,
      roleNoAccess: 1,
      roleUnknown: 1,
      writableUnlocked: 1,
      cloudWritableLocked: 1,
    });
  });

  it('builds a cloned EditingPoolDraft without sharing account_ids reference', () => {
    const pool = makePool({
      id: 'p1',
      name: 'Alpha',
      description: 'Desc',
      account_ids: ['a1', 'a2'],
      strategy: 'round_robin',
      cooldown_base_secs: 45,
    });

    const draft = buildEditingPoolDraft(pool);
    expect(draft).toEqual({
      id: 'p1',
      name: 'Alpha',
      description: 'Desc',
      account_ids: ['a1', 'a2'],
      strategy: 'round_robin',
      cooldown_base_secs: 45,
    });
    expect(draft.account_ids).not.toBe(pool.account_ids);
  });

  it('handles unrecognized roles, disabled writable accounts, and empty drive ID in computeRoleBreakdown', () => {
    const members = [
      makeAccount({ id: 'm1', enabled: false, read_only_lock: false }),
      makeAccount({ id: 'm2', enabled: true, read_only_lock: false }),
    ];
    const roleMap = new Map<string, AccountDriveRole>([
      ['m1::d1', makeRole('m1', 'd1', { role: 'content_manager', can_trash_move: true })],
      ['m2::d1', makeRole('m2', 'd1', { role: 'unexpected_role', can_trash_move: false })],
    ]);

    expect(computeRoleBreakdown(members, 'd1', roleMap)).toEqual({
      roleMgr: 0,
      roleCm: 1,
      roleContrib: 0,
      roleViewer: 0,
      roleNoAccess: 0,
      roleUnknown: 1,
      writableUnlocked: 0,
      cloudWritableLocked: 0,
    });

    expect(computeRoleBreakdown(members, '', roleMap)).toEqual({
      roleMgr: 0,
      roleCm: 0,
      roleContrib: 0,
      roleViewer: 0,
      roleNoAccess: 0,
      roleUnknown: 2,
      writableUnlocked: 0,
      cloudWritableLocked: 0,
    });
  });

  it('excludes healthy accounts with denied_drives when checking overall or matching drive availability', () => {
    const members = [
      makeAccount({ id: 'a1', enabled: true }),
      makeAccount({ id: 'a2', enabled: true }),
    ];
    const healthMap = new Map<string, AccountHealthSnapshot>([
      ['a1', makeHealth('a1', { status: 'healthy', denied_drives: ['drv-1'] })],
      ['a2', makeHealth('a2', { status: 'healthy', denied_drives: undefined })],
    ]);

    expect(countHealthyMembers(members, healthMap)).toBe(1);
    expect(countHealthyMembers(members, healthMap, 'drv-1')).toBe(1);
    expect(countHealthyMembers(members, healthMap, 'drv-2')).toBe(2);
  });

  it('returns empty drive selection when no drives exist or bound drives have zero nodes', () => {
    const pool = makePool({ id: 'pool-empty' });
    expect(resolvePoolDrives(pool, [])).toEqual({
      boundDrives: [],
      selectableDrives: [],
      activeRoleDriveId: '',
      activeRoleDrive: undefined,
      maxBoundNodes: 0,
      poolRec: null,
    });

    const zeroNodeDrive = makeDrive({ drive_id: 'd0', pool_id: 'pool-empty', total_nodes: 0 });
    const sel = resolvePoolDrives(pool, [zeroNodeDrive]);
    expect(sel.boundDrives).toEqual([zeroNodeDrive]);
    expect(sel.maxBoundNodes).toBe(0);
    expect(sel.poolRec).toBeNull();
  });

  it('deduplicates repeated account_ids and ignores non-finite or negative drive total_nodes', () => {
    const a1 = makeAccount({ id: 'a1', name: 'A1' });
    const pool = makePool({ id: 'pool-dup', account_ids: ['a1', 'a1', 'missing', 'a1'] });
    const accountMap = new Map<string, GoogleAccount>([['a1', a1]]);
    expect(resolvePoolMembers(pool, accountMap)).toEqual([a1]);

    const nanDrive = makeDrive({
      drive_id: 'd-nan',
      pool_id: 'pool-dup',
      total_nodes: Number.NaN,
    });
    const infDrive = makeDrive({
      drive_id: 'd-inf',
      pool_id: 'pool-dup',
      total_nodes: Number.POSITIVE_INFINITY,
    });
    const negDrive = makeDrive({
      drive_id: 'd-neg',
      pool_id: 'pool-dup',
      total_nodes: -100,
    });
    const sel = resolvePoolDrives(pool, [nanDrive, infDrive, negDrive]);
    expect(sel.maxBoundNodes).toBe(0);
    expect(sel.poolRec).toBeNull();
  });
});
