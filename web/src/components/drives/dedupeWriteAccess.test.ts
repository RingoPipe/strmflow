import { describe, expect, it } from 'vitest';
import type { AccountDriveRole } from '../../types';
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
});
