import { describe, expect, it } from 'vitest';
import { makeAccount, makePool } from '../../../test/fixtures';
import type { AccountHealthSnapshot } from '../../../types/accounts';
import {
  buildHealthCapsuleSegments,
  buildHealthCapsuleTitle,
  computeAccountHealthStats,
} from './accountHealthStats';

function makeHealth(overrides: Partial<AccountHealthSnapshot>): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 0,
    total_requests: 5,
    total_errors: 0,
    avg_latency_ms: 40,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

describe('accountHealthStats', () => {
  it('returns 100% healthy and 0% pooled when there are no accounts', () => {
    const stats = computeAccountHealthStats([], new Map(), []);

    expect(stats).toEqual({
      healthy: 0,
      restricted: 0,
      cooling: 0,
      dead: 0,
      disabled: 0,
      healthyPct: 100,
      pooledCount: 0,
      pooledPct: 0,
    });
    expect(buildHealthCapsuleTitle(stats)).toBe('0 健康 · 0 受限 · 0 冷却 · 0 失效');
    expect(buildHealthCapsuleSegments(stats, 0)).toEqual([
      { key: 'empty', percent: 100, tone: 'neutral' },
    ]);
  });

  it('classifies healthy, cooling, dead, restricted, legacy denied-drive, and disabled accounts accurately', () => {
    const accounts = [
      makeAccount({ id: 'ok-1' }),
      makeAccount({ id: 'cool-1' }),
      makeAccount({ id: 'dead-1' }),
      makeAccount({ id: 'rest-1' }),
      makeAccount({ id: 'legacy-denied-1' }),
      makeAccount({ id: 'dis-no-snap', enabled: false }),
      makeAccount({ id: 'dis-snap', enabled: true }),
    ];

    const healthMap = new Map<string, AccountHealthSnapshot>([
      [
        'cool-1',
        makeHealth({ account_id: 'cool-1', status: 'cooling', cooldown_remaining_secs: 30 }),
      ],
      [
        'dead-1',
        makeHealth({ account_id: 'dead-1', status: 'dead', dead_reason: 'invalid_grant' }),
      ],
      [
        'rest-1',
        makeHealth({ account_id: 'rest-1', status: 'restricted', denied_drives: ['td-1'] }),
      ],
      [
        'legacy-denied-1',
        makeHealth({ account_id: 'legacy-denied-1', status: 'healthy', denied_drives: ['td-2'] }),
      ],
      ['dis-snap', makeHealth({ account_id: 'dis-snap', status: 'disabled' })],
    ]);

    const pools = [
      makePool({ id: 'p-1', account_ids: ['ok-1', 'cool-1'] }),
      makePool({ id: 'p-2', account_ids: ['cool-1', 'dead-1', 'unknown-id'] }),
    ];

    const stats = computeAccountHealthStats(accounts, healthMap, pools);

    expect(stats).toEqual({
      healthy: 1,
      restricted: 2,
      cooling: 1,
      dead: 1,
      disabled: 2,
      healthyPct: 14.3,
      pooledCount: 3,
      pooledPct: 43,
    });
    expect(buildHealthCapsuleTitle(stats)).toBe('1 健康 · 2 受限 · 1 冷却 · 1 失效 · 2 停用');

    const segments = buildHealthCapsuleSegments(stats, accounts.length);
    expect(segments.map((s) => s.key)).toEqual(['good', 'warn', 'bad', 'disabled']);
    expect(segments[0].percent).toBeCloseTo((1 / 7) * 100);
    expect(segments[1].percent).toBeCloseTo((3 / 7) * 100);
    expect(segments[2].percent).toBeCloseTo((1 / 7) * 100);
    expect(segments[3].percent).toBeCloseTo((2 / 7) * 100);
  });
});
