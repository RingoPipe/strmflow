import { afterEach, describe, expect, it, vi } from 'vitest';
import { makeAccount, makePool } from '../../test/fixtures';
import {
  COLLAPSED_POOLS_STORAGE_KEY,
  buildAccountMap,
  buildHealthMap,
  buildRoleMap,
  createNewPoolDraft,
  formatDeletePoolToast,
  formatProbeRolesToast,
  formatTestPoolToast,
  getPoolAuthModalInitialState,
  normalizeCooldownBaseSecs,
  readCollapsedPoolsStorage,
  writeCollapsedPoolsStorage,
} from './accountPoolHelpers';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('accountPoolHelpers', () => {
  it('builds lookup maps for accounts, health snapshots, and drive roles', () => {
    const acc = makeAccount({ id: 'acc-1', name: 'Primary' });
    expect(buildAccountMap([acc]).get('acc-1')).toBe(acc);

    const health = {
      account_id: 'acc-1',
      status: 'healthy' as const,
      inflight: 0,
      total_requests: 5,
      total_errors: 0,
      avg_latency_ms: 20,
      consecutive_failures: 0,
      cooldown_remaining_secs: 0,
      dead_reason: null,
      denied_drives: [],
    };
    expect(buildHealthMap([health]).get('acc-1')).toBe(health);

    const role = {
      account_id: 'acc-1',
      drive_id: 'drv-1',
      role: 'manager',
      can_read: true,
      can_upload: true,
      can_trash_move: true,
      error: '',
      checked_at: '2026-01-01T00:00:00Z',
    };
    expect(buildRoleMap([role]).get('acc-1::drv-1')).toBe(role);
  });

  it('creates a new pool draft containing only enabled accounts', () => {
    const draft = createNewPoolDraft([
      makeAccount({ id: 'acc-1', enabled: true }),
      makeAccount({ id: 'acc-2', enabled: false }),
      makeAccount({ id: 'acc-3' }),
    ]);
    expect(draft).toEqual({
      name: '',
      description: '',
      account_ids: ['acc-1', 'acc-3'],
      strategy: 'least_inflight',
      cooldown_base_secs: 15,
    });
  });

  it('formats delete, test, and role probe toast messages', () => {
    expect(formatDeletePoolToast('Pool A', false)).toBe(
      '已删除号池「Pool A」（池内账号记录已保留）'
    );
    expect(formatDeletePoolToast('Pool A', true, 4)).toBe(
      '已删除号池「Pool A」，已同步删除 4 个本地 SA 记录'
    );
    expect(formatDeletePoolToast('Pool A', true)).toBe(
      '已删除号池「Pool A」，已同步删除 0 个本地 SA 记录'
    );

    expect(formatTestPoolToast({ ok_count: 3, total: 3 })).toEqual({
      type: 'success',
      text: '测活完成：3 / 3 个账号令牌签发正常',
    });
    expect(formatTestPoolToast({ ok_count: 2, total: 5 })).toEqual({
      type: 'error',
      text: '测活完成：正常 2，异常 3',
    });

    expect(
      formatProbeRolesToast({
        drives_probed: 1,
        summary_by_drive: [
          {
            drive_name: 'Movies',
            manager: 1,
            content_manager: 2,
            viewer: 3,
            no_access: 0,
          },
        ],
      })
    ).toBe('权限检测完成（1 盘）：Movies：管理员 1 · 内容管理员 2 · 查看者 3');

    expect(
      formatProbeRolesToast({
        drives_probed: 2,
        summary_by_drive: [
          {
            drive_name: 'Movies',
            manager: 1,
            content_manager: 0,
            viewer: 0,
            no_access: 4,
          },
        ],
      })
    ).toBe('权限检测完成（2 盘）：Movies：管理员 1 · 内容管理员 0 · 查看者 0 · 无权限 4');

    expect(formatProbeRolesToast({ drives_probed: 0, summary_by_drive: [] })).toBe(
      '权限检测完成（0 盘）：已检测 0 个网盘'
    );
  });

  it('builds auth modal initial state with default and explicit tabs', () => {
    const pool = makePool({ id: 'pool-1', name: 'Pool 1' });
    expect(getPoolAuthModalInitialState(pool)).toEqual({ pool, initialTab: 'grant' });
    expect(getPoolAuthModalInitialState(pool, 'cleanup')).toEqual({
      pool,
      initialTab: 'cleanup',
    });
  });

  it('safely reads and writes collapsed pool storage across corrupted, non-object, and error cases', () => {
    localStorage.removeItem(COLLAPSED_POOLS_STORAGE_KEY);
    expect(readCollapsedPoolsStorage()).toEqual({});

    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, '{invalid');
    expect(readCollapsedPoolsStorage()).toEqual({});

    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, 'null');
    expect(readCollapsedPoolsStorage()).toEqual({});

    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, '[true, false]');
    expect(readCollapsedPoolsStorage()).toEqual({});

    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, '"plain-string"');
    expect(readCollapsedPoolsStorage()).toEqual({});

    localStorage.setItem(
      COLLAPSED_POOLS_STORAGE_KEY,
      JSON.stringify({ 'pool-1': true, 'pool-2': false, bad: 'yes', num: 1 })
    );
    expect(readCollapsedPoolsStorage()).toEqual({ 'pool-1': true, 'pool-2': false });

    writeCollapsedPoolsStorage({ 'pool-3': true });
    expect(localStorage.getItem(COLLAPSED_POOLS_STORAGE_KEY)).toBe('{"pool-3":true}');

    vi.spyOn(localStorage, 'getItem').mockImplementationOnce(() => {
      throw new Error('SecurityError');
    });
    expect(readCollapsedPoolsStorage()).toEqual({});

    vi.spyOn(localStorage, 'setItem').mockImplementationOnce(() => {
      throw new Error('QuotaExceededError');
    });
    expect(() => writeCollapsedPoolsStorage({ 'pool-4': true })).not.toThrow();

    localStorage.setItem(
      COLLAPSED_POOLS_STORAGE_KEY,
      '{"__proto__":true,"constructor":true,"prototype":true,"pool-safe":true}'
    );
    const sanitized = readCollapsedPoolsStorage();
    expect(sanitized).toEqual({ 'pool-safe': true });
    expect(Object.prototype.hasOwnProperty.call(sanitized, '__proto__')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(sanitized, 'constructor')).toBe(false);
  });

  it('normalizes cooldown_base_secs and sanitizes boundary counts in toast formatters', () => {
    expect(normalizeCooldownBaseSecs(Number.NaN)).toBe(15);
    expect(normalizeCooldownBaseSecs(Number.POSITIVE_INFINITY)).toBe(15);
    expect(normalizeCooldownBaseSecs(Number.NEGATIVE_INFINITY)).toBe(15);
    expect(normalizeCooldownBaseSecs(-10)).toBe(5);
    expect(normalizeCooldownBaseSecs(0)).toBe(5);
    expect(normalizeCooldownBaseSecs(4.2)).toBe(5);
    expect(normalizeCooldownBaseSecs(15.6)).toBe(16);
    expect(normalizeCooldownBaseSecs(9999)).toBe(600);

    expect(formatDeletePoolToast('Pool A', true, Number.NaN)).toBe(
      '已删除号池「Pool A」，已同步删除 0 个本地 SA 记录'
    );
    expect(formatDeletePoolToast('Pool A', true, -3)).toBe(
      '已删除号池「Pool A」，已同步删除 0 个本地 SA 记录'
    );

    expect(formatTestPoolToast({ ok_count: 5, total: 3 })).toEqual({
      type: 'success',
      text: '测活完成：3 / 3 个账号令牌签发正常',
    });
    expect(formatTestPoolToast({ ok_count: -2, total: Number.NaN })).toEqual({
      type: 'success',
      text: '测活完成：0 / 0 个账号令牌签发正常',
    });

    expect(
      formatProbeRolesToast({
        drives_probed: Number.NaN,
        summary_by_drive: [
          {
            drive_name: 'Movies',
            manager: -1,
            content_manager: Number.NaN,
            viewer: 2.9,
            no_access: -4,
          },
        ],
      })
    ).toBe('权限检测完成（0 盘）：Movies：管理员 0 · 内容管理员 0 · 查看者 2');
  });
});
