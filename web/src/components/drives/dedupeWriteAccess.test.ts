import { describe, expect, it } from 'vitest';
import type { AccountDriveRole } from '../../types/accounts';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import { resolveDedupeWriteAccess } from './dedupeWriteAccess';

function makeRole(overrides: Partial<AccountDriveRole> = {}): AccountDriveRole {
  return {
    account_id: 'acc-1',
    drive_id: 'drv-1',
    role: 'content_manager',
    can_read: true,
    can_upload: true,
    can_trash_move: true,
    error: '',
    checked_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

describe('resolveDedupeWriteAccess', () => {
  it('uses chosen writePoolId when specified and summarizes roles accurately', () => {
    const accounts = [
      makeAccount({ id: 'sa-mgr', name: 'SA Manager' }),
      makeAccount({ id: 'sa-cm', name: 'SA ContentMgr' }),
      makeAccount({ id: 'sa-viewer', name: 'SA Viewer' }),
      makeAccount({ id: 'sa-commenter', name: 'SA Commenter' }),
      makeAccount({ id: 'sa-disabled', name: 'SA Disabled', enabled: false }),
      makeAccount({ id: 'sa-ro', name: 'SA ReadOnly', read_only_lock: true }),
    ];
    const pool = makePool({
      id: 'pool-write',
      name: 'Write Pool',
      account_ids: [
        'sa-mgr',
        'sa-cm',
        'sa-viewer',
        'sa-commenter',
        'sa-disabled',
        'sa-ro',
        'sa-missing',
      ],
    });
    const roles: AccountDriveRole[] = [
      makeRole({ account_id: 'sa-mgr', drive_id: 'drv-1', role: 'manager', can_trash_move: true }),
      makeRole({
        account_id: 'sa-cm',
        drive_id: 'drv-1',
        role: 'content_manager',
        can_trash_move: true,
      }),
      makeRole({
        account_id: 'sa-viewer',
        drive_id: 'drv-1',
        role: 'viewer',
        can_trash_move: false,
      }),
      makeRole({
        account_id: 'sa-commenter',
        drive_id: 'drv-1',
        role: 'commenter',
        can_trash_move: false,
      }),
      makeRole({
        account_id: 'sa-disabled',
        drive_id: 'drv-1',
        role: 'content_manager',
        can_trash_move: true,
      }),
      makeRole({
        account_id: 'sa-ro',
        drive_id: 'drv-1',
        role: 'manager',
        can_trash_move: true,
      }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'sa-mgr' }),
      writePoolId: 'pool-write',
      accounts,
      pools: [pool],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(2);
    expect(res.dedupeWriteBlocked).toBe(false);
    expect(res.writeSourceDesc).toBe(
      '指定号池「Write Pool」：2 个可写账号（内容管理员 4 / 查看者 2）'
    );
    expect(res.summarizePool(pool)).toEqual({
      writableReady: 2,
      contentMgrs: 4,
      viewers: 2,
      total: 7,
    });
  });

  it('blocks writes without falling back when chosen writePoolId has zero writable accounts', () => {
    const accounts = [
      makeAccount({ id: 'acc-primary', name: 'Primary Writable' }),
      makeAccount({ id: 'sa-viewer', name: 'Viewer SA' }),
    ];
    const pool = makePool({
      id: 'pool-ro',
      name: 'Viewer Pool',
      account_ids: ['sa-viewer'],
    });
    const roles: AccountDriveRole[] = [
      makeRole({
        account_id: 'sa-viewer',
        drive_id: 'drv-1',
        role: 'viewer',
        can_trash_move: false,
      }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-primary' }),
      writePoolId: 'pool-ro',
      accounts,
      pools: [pool],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(0);
    expect(res.dedupeWriteBlocked).toBe(true);
    expect(res.writeSourceDesc).toContain('指定号池「Viewer Pool」：0 个可写账号');
  });

  it('automatically uses the drive bound pool when it contains writable accounts', () => {
    const accounts = [
      makeAccount({ id: 'acc-primary', name: 'Primary', read_only_lock: true }),
      makeAccount({ id: 'sa-1', name: 'SA 1' }),
      makeAccount({ id: 'sa-2', name: 'SA 2' }),
    ];
    const boundPool = makePool({
      id: 'pool-bound',
      name: 'Bound Pool',
      account_ids: ['sa-1', 'sa-2'],
    });
    const roles: AccountDriveRole[] = [
      makeRole({
        account_id: 'sa-1',
        drive_id: 'drv-1',
        role: 'content_manager',
        can_trash_move: true,
      }),
      makeRole({ account_id: 'sa-2', drive_id: 'drv-1', role: 'viewer', can_trash_move: false }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-primary', pool_id: 'pool-bound' }),
      accounts,
      pools: [boundPool],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(1);
    expect(res.dedupeWriteBlocked).toBe(false);
    expect(res.writeSourceDesc).toBe('自动使用绑定号池「Bound Pool」内的 1 个可写账号');
  });

  it('falls back to primary account when bound pool has no writable accounts or is absent', () => {
    const accounts = [
      makeAccount({ id: 'acc-primary', name: 'Main OAuth' }),
      makeAccount({ id: 'sa-viewer', name: 'Viewer SA' }),
    ];
    const boundPool = makePool({
      id: 'pool-bound',
      name: 'Read Only Pool',
      account_ids: ['sa-viewer'],
    });
    const roles: AccountDriveRole[] = [
      makeRole({
        account_id: 'sa-viewer',
        drive_id: 'drv-1',
        role: 'viewer',
        can_trash_move: false,
      }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-primary', pool_id: 'pool-bound' }),
      accounts,
      pools: [boundPool],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(1);
    expect(res.dedupeWriteBlocked).toBe(false);
    expect(res.writeSourceDesc).toBe('自动回落网盘主账号「Main OAuth」（单可写号）');
  });

  it('uses dupDrv.account_id in fallback description when primary account name is empty', () => {
    const accounts = [makeAccount({ id: 'acc-unnamed', name: '' })];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-unnamed' }),
      accounts,
      pools: [],
      accountDriveRoles: [],
    });

    expect(res.effectiveWritableCount).toBe(1);
    expect(res.writeSourceDesc).toBe('自动回落网盘主账号「acc-unnamed」（单可写号）');
  });

  it('treats role "error", missing role, and roles for other drives as writable when account is enabled and unlocked', () => {
    const accounts = [
      makeAccount({ id: 'sa-err', name: 'SA Error Role' }),
      makeAccount({ id: 'sa-unprobed', name: 'SA Unprobed' }),
      makeAccount({ id: 'sa-other-drive', name: 'SA Other Drive' }),
    ];
    const pool = makePool({
      id: 'pool-1',
      name: 'Fallback Pool',
      account_ids: ['sa-err', 'sa-unprobed', 'sa-other-drive'],
    });
    const roles: AccountDriveRole[] = [
      makeRole({
        account_id: 'sa-err',
        drive_id: 'drv-1',
        role: 'error',
        can_trash_move: false,
      }),
      makeRole({
        account_id: 'sa-other-drive',
        drive_id: 'drv-other',
        role: 'viewer',
        can_trash_move: false,
      }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', pool_id: 'pool-1' }),
      accounts,
      pools: [pool],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(3);
    expect(res.dedupeWriteBlocked).toBe(false);
  });

  it('reports read-only lock reason when primary account has read_only_lock enabled', () => {
    const accounts = [
      makeAccount({ id: 'acc-locked', name: 'Locked OAuth', read_only_lock: true }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-locked' }),
      accounts,
      pools: [],
      accountDriveRoles: [],
    });

    expect(res.effectiveWritableCount).toBe(0);
    expect(res.dedupeWriteBlocked).toBe(true);
    expect(res.writeSourceDesc).toBe(
      '主账号「Locked OAuth」已开只读锁，且绑定号池内无可用内容管理员'
    );
  });

  it('reports generic blocked message when primary account is missing, disabled, or lacks trash/move permission', () => {
    const disabledAcc = makeAccount({ id: 'acc-disabled', name: 'Disabled', enabled: false });
    const viewerAcc = makeAccount({ id: 'acc-viewer', name: 'Viewer' });

    const missingRes = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: undefined,
      accounts: [],
      pools: [],
      accountDriveRoles: [],
    });
    expect(missingRes.dedupeWriteBlocked).toBe(true);
    expect(missingRes.writeSourceDesc).toBe('当前所选通道无可用内容管理员/读写账号');

    const disabledRes = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-disabled' }),
      accounts: [disabledAcc],
      pools: [],
      accountDriveRoles: [],
    });
    expect(disabledRes.dedupeWriteBlocked).toBe(true);
    expect(disabledRes.writeSourceDesc).toBe('当前所选通道无可用内容管理员/读写账号');

    const viewerRes = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'acc-viewer' }),
      accounts: [viewerAcc],
      pools: [],
      accountDriveRoles: [
        makeRole({
          account_id: 'acc-viewer',
          drive_id: 'drv-1',
          role: 'viewer',
          can_trash_move: false,
        }),
      ],
    });
    expect(viewerRes.dedupeWriteBlocked).toBe(true);
    expect(viewerRes.writeSourceDesc).toBe('当前所选通道无可用内容管理员/读写账号');
  });

  it('preserves first-match semantics for duplicate accounts, pools, and roles and caches summarizePool', () => {
    const accounts = [
      makeAccount({ id: 'sa-1', name: 'First SA', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'sa-1', name: 'Shadow SA', enabled: false, read_only_lock: true }),
    ];
    const poolFirst = makePool({ id: 'pool-1', name: 'First Pool', account_ids: ['sa-1'] });
    const poolShadow = makePool({ id: 'pool-1', name: 'Shadow Pool', account_ids: [] });
    const roles: AccountDriveRole[] = [
      makeRole({
        account_id: 'sa-1',
        drive_id: 'drv-1',
        role: 'content_manager',
        can_trash_move: true,
      }),
      makeRole({
        account_id: 'sa-1',
        drive_id: 'drv-1',
        role: 'viewer',
        can_trash_move: false,
      }),
    ];

    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-1',
      dupDrv: makeDrive({ drive_id: 'drv-1', account_id: 'sa-1', pool_id: 'pool-1' }),
      writePoolId: 'pool-1',
      accounts,
      pools: [poolFirst, poolShadow],
      accountDriveRoles: roles,
    });

    expect(res.effectiveWritableCount).toBe(1);
    expect(res.writeSourceDesc).toBe(
      '指定号池「First Pool」：1 个可写账号（内容管理员 1 / 查看者 0）'
    );

    const firstSummary = res.summarizePool(poolFirst);
    const secondSummary = res.summarizePool(poolFirst);
    expect(secondSummary).toBe(firstSummary);
  });

  it('summarizes 50 pools across 500 accounts and 10,000 roles faster than unindexed scans', () => {
    const accounts = Array.from({ length: 500 }, (_, i) =>
      makeAccount({
        id: `sa-${i}`,
        name: `SA ${i}`,
        enabled: i % 10 !== 0,
        read_only_lock: i % 15 === 0,
      })
    );
    const pools = Array.from({ length: 50 }, (_, p) =>
      makePool({
        id: `pool-${p}`,
        name: `Pool ${p}`,
        account_ids: Array.from({ length: 30 }, (_, m) => `sa-${(p * 10 + m) % 500}`),
      })
    );
    const roles: AccountDriveRole[] = [];
    for (let d = 0; d < 20; d++) {
      for (let a = 0; a < 500; a++) {
        roles.push(
          makeRole({
            account_id: `sa-${a}`,
            drive_id: `drv-${d}`,
            role: a % 3 === 0 ? 'content_manager' : 'viewer',
            can_trash_move: a % 3 === 0,
          })
        );
      }
    }
    const targetDrive = makeDrive({ drive_id: 'drv-19', account_id: 'sa-0', pool_id: 'pool-49' });

    const t0Baseline = performance.now();
    const baselineSummaries = pools.map((pool) => {
      let writableReady = 0;
      let contentMgrs = 0;
      let viewers = 0;
      for (const aid of pool.account_ids) {
        const acc = accounts.find((a) => a.id === aid);
        const r = roles.find((item) => item.account_id === aid && item.drive_id === 'drv-19');
        const writable =
          Boolean(acc && acc.enabled !== false && !acc.read_only_lock) &&
          (r && r.role !== 'error' ? r.can_trash_move : true);
        if (writable) writableReady++;
        if (r && (r.role === 'manager' || r.role === 'content_manager')) contentMgrs++;
        else if (r && (r.role === 'viewer' || r.role === 'commenter')) viewers++;
      }
      return { writableReady, contentMgrs, viewers, total: pool.account_ids.length };
    });
    const baselineMs = performance.now() - t0Baseline;

    const t0Indexed = performance.now();
    const res = resolveDedupeWriteAccess({
      dupDriveId: 'drv-19',
      dupDrv: targetDrive,
      writePoolId: 'pool-49',
      accounts,
      pools,
      accountDriveRoles: roles,
    });
    const indexedSummaries = pools.map((pool) => res.summarizePool(pool));
    const indexedMs = performance.now() - t0Indexed;

    expect(indexedSummaries).toEqual(baselineSummaries);
    expect(indexedMs).toBeLessThan(baselineMs);
  });
});
