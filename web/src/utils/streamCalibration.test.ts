import { describe, expect, it } from 'vitest';
import { makeAccount, makePool } from '../test/fixtures';
import {
  autoCloudWriteStreams,
  autoMetaDownloadStreams,
  buildCarrierLookupIndex,
  countDistinctProjects,
  extractGcpProjectFromSaEmail,
  formatPerAccountLoad,
  hardCloudWriteStreamCap,
  hardMetaDownloadStreamCap,
  hardTreeStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedMetaDownloadStreamCap,
  recommendedTreeStreamCap,
  resolveCarrierSummary,
} from './streamCalibration';

describe('extractGcpProjectFromSaEmail', () => {
  it('extracts lowercase project ID from valid service account emails', () => {
    expect(extractGcpProjectFromSaEmail('worker-1@my-gcp-proj-42.iam.gserviceaccount.com')).toBe(
      'my-gcp-proj-42'
    );
    expect(extractGcpProjectFromSaEmail('  BOT@Proj-Alpha.IAM.GSERVICEACCOUNT.COM  ')).toBe(
      'proj-alpha'
    );
  });

  it('returns null for non-service-account or empty emails', () => {
    expect(extractGcpProjectFromSaEmail('user@gmail.com')).toBeNull();
    expect(extractGcpProjectFromSaEmail('bad@proj_underscore.iam.gserviceaccount.com')).toBeNull();
    expect(extractGcpProjectFromSaEmail('@proj-alpha.iam.gserviceaccount.com')).toBeNull();
    expect(extractGcpProjectFromSaEmail('bad email@proj-alpha.iam.gserviceaccount.com')).toBeNull();
    expect(extractGcpProjectFromSaEmail('')).toBeNull();
  });
});

describe('countDistinctProjects', () => {
  it('deduplicates enabled SA and OAuth projects with proper fallbacks and minimum of 1', () => {
    expect(countDistinctProjects([])).toBe(1);
    expect(countDistinctProjects([makeAccount({ id: 'disabled', enabled: false })])).toBe(1);

    const accounts = [
      // Two SAs in the same explicit project
      makeAccount({
        id: 'sa-1',
        auth_type: 'service_account',
        sa_project_id: 'Proj-A',
        email: 'a1@ignored.iam.gserviceaccount.com',
      }),
      makeAccount({
        id: 'sa-2',
        auth_type: 'service_account',
        sa_project_id: '  proj-a ',
        email: 'a2@ignored.iam.gserviceaccount.com',
      }),
      // SA inferred from email
      makeAccount({
        id: 'sa-3',
        auth_type: 'service_account',
        sa_project_id: '',
        email: 'b1@proj-b.iam.gserviceaccount.com',
      }),
      // SA with non-standard email falls back to account id
      makeAccount({
        id: 'sa-4',
        auth_type: 'service_account',
        sa_project_id: '',
        email: 'custom@example.com',
      }),
      // Two OAuth accounts sharing the same client_id
      makeAccount({ id: 'oa-1', auth_type: 'oauth', client_id: 'cid-1' }),
      makeAccount({ id: 'oa-2', auth_type: 'oauth', client_id: 'cid-1' }),
      // OAuth without client_id falls back to account id
      makeAccount({ id: 'oa-3', auth_type: 'oauth', client_id: '  ' }),
      makeAccount({ id: 'oa-4', auth_type: 'oauth', client_id: undefined }),
      // Disabled account is ignored
      makeAccount({
        id: 'sa-off',
        auth_type: 'service_account',
        sa_project_id: 'proj-off',
        enabled: false,
      }),
    ];

    // Distinct keys: gcp:proj-a, gcp:proj-b, sa:sa-4, oauth:cid-1, oauth:oa-3, oauth:oa-4 => 6
    expect(countDistinctProjects(accounts)).toBe(6);
  });
});

describe('resolveCarrierSummary', () => {
  it('resolves active pool members and distinct projects', () => {
    const accounts = [
      makeAccount({ id: 'sa-1', auth_type: 'service_account', sa_project_id: 'p1', enabled: true }),
      makeAccount({ id: 'sa-2', auth_type: 'service_account', sa_project_id: 'p2', enabled: true }),
      makeAccount({
        id: 'sa-3',
        auth_type: 'service_account',
        sa_project_id: 'p3',
        enabled: false,
      }),
    ];
    const pools = [
      makePool({ id: 'pool-1', name: 'Fast Pool', account_ids: ['sa-1', 'sa-2', 'sa-3'] }),
    ];

    expect(resolveCarrierSummary('pool-1', 'sa-1', pools, accounts)).toEqual({
      accountCount: 2,
      projectCount: 2,
      isPool: true,
      poolName: 'Fast Pool',
    });
  });

  it('falls back to pool account_ids length and projectCount 1 when no members are enabled', () => {
    const accounts = [makeAccount({ id: 'sa-1', enabled: false })];
    const pools = [
      makePool({ id: 'pool-disabled', name: 'Paused', account_ids: ['sa-1', 'sa-2'] }),
    ];

    expect(resolveCarrierSummary('pool-disabled', undefined, pools, accounts)).toEqual({
      accountCount: 2,
      projectCount: 1,
      isPool: true,
      poolName: 'Paused',
    });
  });

  it('falls back to primary account when pool is absent or empty', () => {
    const accounts = [makeAccount({ id: 'acc-1', enabled: true })];
    const pools = [makePool({ id: 'empty-pool', account_ids: [] })];

    expect(resolveCarrierSummary('empty-pool', 'acc-1', pools, accounts)).toEqual({
      accountCount: 1,
      projectCount: 1,
      isPool: false,
      poolName: '',
    });

    expect(resolveCarrierSummary(undefined, 'missing-id', pools, accounts)).toEqual({
      accountCount: 1,
      projectCount: 1,
      isPool: false,
      poolName: '',
    });
  });

  it('matches unindexed behavior with CarrierLookupIndex including duplicates and empty pools', () => {
    const accounts = [
      makeAccount({ id: 'sa-1', auth_type: 'service_account', sa_project_id: 'p1', enabled: true }),
      // Duplicate account ID with different project and enabled state must be ignored (first-match)
      makeAccount({
        id: 'sa-1',
        auth_type: 'service_account',
        sa_project_id: 'p-shadow',
        enabled: false,
      }),
      makeAccount({ id: 'sa-2', auth_type: 'service_account', sa_project_id: 'p2', enabled: true }),
      makeAccount({ id: 'acc-primary', auth_type: 'oauth', client_id: 'cid-1', enabled: true }),
    ];
    const pools = [
      makePool({
        id: 'pool-dup-members',
        name: 'First Pool',
        account_ids: ['sa-1', 'sa-1', 'sa-2'],
      }),
      // Duplicate pool ID must be ignored (first-match)
      makePool({
        id: 'pool-dup-members',
        name: 'Shadow Pool',
        account_ids: ['sa-2'],
      }),
      // Duplicate pool ID where first match is empty must fall back to primary account
      makePool({ id: 'pool-empty-first', name: 'Empty First', account_ids: [] }),
      makePool({ id: 'pool-empty-first', name: 'Non-Empty Shadow', account_ids: ['sa-1', 'sa-2'] }),
    ];

    const index = buildCarrierLookupIndex(pools, accounts);

    const cases: Array<[string | undefined, string | undefined]> = [
      ['pool-dup-members', 'acc-primary'],
      ['pool-empty-first', 'acc-primary'],
      ['missing-pool', 'acc-primary'],
      [undefined, 'sa-1'],
      [undefined, 'missing-acc'],
      [undefined, undefined],
    ];

    for (const [poolId, primaryId] of cases) {
      expect(resolveCarrierSummary(poolId, primaryId, pools, accounts, index)).toEqual(
        resolveCarrierSummary(poolId, primaryId, pools, accounts)
      );
    }

    // Duplicate pool.account_ids entries preserve counting semantics (3 members, 2 distinct projects)
    expect(
      resolveCarrierSummary('pool-dup-members', 'acc-primary', pools, accounts, index)
    ).toEqual({
      accountCount: 3,
      projectCount: 2,
      isPool: true,
      poolName: 'First Pool',
    });
  });

  it('resolves large synthetic workloads faster with CarrierLookupIndex than unindexed scans', () => {
    const accounts = Array.from({ length: 500 }, (_, i) =>
      makeAccount({
        id: `sa-${i}`,
        auth_type: 'service_account',
        sa_project_id: `proj-${i % 25}`,
        enabled: i % 10 !== 0,
      })
    );
    const pools = Array.from({ length: 50 }, (_, p) =>
      makePool({
        id: `pool-${p}`,
        name: `Pool ${p}`,
        account_ids: Array.from({ length: 40 }, (_, m) => `sa-${(p * 10 + m) % 500}`),
      })
    );
    const queries = Array.from({ length: 200 }, (_, i) => ({
      poolId: i % 5 === 0 ? undefined : `pool-${i % 50}`,
      primaryId: `sa-${i % 500}`,
    }));

    const t0Unindexed = performance.now();
    const unindexedResults = queries.map((q) =>
      resolveCarrierSummary(q.poolId, q.primaryId, pools, accounts)
    );
    const unindexedMs = performance.now() - t0Unindexed;

    const t0Indexed = performance.now();
    const index = buildCarrierLookupIndex(pools, accounts);
    const indexedResults = queries.map((q) =>
      resolveCarrierSummary(q.poolId, q.primaryId, pools, accounts, index)
    );
    const indexedMs = performance.now() - t0Indexed;

    expect(indexedResults).toEqual(unindexedResults);
    expect(indexedMs).toBeLessThan(unindexedMs);
  });
});

describe('stream cap and auto concurrency calculations', () => {
  it('computes tree-list recommended and hard caps', () => {
    expect(recommendedTreeStreamCap(0, 0)).toBe(16);
    expect(recommendedTreeStreamCap(1, 5)).toBe(16);
    expect(recommendedTreeStreamCap(4, 1)).toBe(32);
    expect(recommendedTreeStreamCap(50, 1)).toBe(200);
    expect(recommendedTreeStreamCap(100, 5)).toBe(512);

    expect(hardTreeStreamCap(0)).toBe(36);
    expect(hardTreeStreamCap(1)).toBe(36);
    expect(hardTreeStreamCap(2)).toBe(512);
  });

  it('computes metadata download caps and auto stream counts', () => {
    expect(recommendedMetaDownloadStreamCap(1, 1)).toBe(24);
    expect(recommendedMetaDownloadStreamCap(2, 1)).toBe(24);
    expect(recommendedMetaDownloadStreamCap(10, 1)).toBe(80);
    expect(recommendedMetaDownloadStreamCap(30, 1)).toBe(128);
    expect(recommendedMetaDownloadStreamCap(50, 3)).toBe(256);

    expect(hardMetaDownloadStreamCap(1)).toBe(48);
    expect(hardMetaDownloadStreamCap(2)).toBe(320);

    // Local mount always returns 4
    expect(autoMetaDownloadStreams(20, 4, true, 100)).toBe(4);
    // Single account base is 16
    expect(autoMetaDownloadStreams(1, 1, false)).toBe(16);
    // <= 10 accounts: min(48, n * 6)
    expect(autoMetaDownloadStreams(5, 1, false)).toBe(30);
    expect(autoMetaDownloadStreams(10, 1, false)).toBe(48);
    // > 10 accounts: min(96, n * 4)
    expect(autoMetaDownloadStreams(15, 2, false)).toBe(60);
    expect(autoMetaDownloadStreams(40, 2, false)).toBe(96);
    // Cap override clamps down and is bounded by hard cap
    expect(autoMetaDownloadStreams(10, 1, false, 12)).toBe(12);
    expect(autoMetaDownloadStreams(1, 1, false, 999)).toBe(16);
  });

  it('computes cloud write caps and auto stream counts', () => {
    expect(recommendedCloudWriteStreamCap(1)).toBe(6);
    expect(recommendedCloudWriteStreamCap(2)).toBe(8);
    expect(recommendedCloudWriteStreamCap(10)).toBe(12);

    expect(hardCloudWriteStreamCap(1)).toBe(8);
    expect(hardCloudWriteStreamCap(2)).toBe(16);

    expect(autoCloudWriteStreams(1)).toBe(4);
    expect(autoCloudWriteStreams(2)).toBe(6);
    expect(autoCloudWriteStreams(3)).toBe(6);
    expect(autoCloudWriteStreams(4)).toBe(8);
    expect(autoCloudWriteStreams(4, 3)).toBe(3);
    expect(autoCloudWriteStreams(1, 20)).toBe(4);
  });

  it('formats per-account load as integer or one-decimal string', () => {
    expect(formatPerAccountLoad(16, 4)).toBe('4 流/号');
    expect(formatPerAccountLoad(10, 3)).toBe('3.3 流/号');
    expect(formatPerAccountLoad(8, 0)).toBe('8 流/号');
  });

  it('sanitizes NaN, Infinity, and negative inputs across stream cap and load helpers', () => {
    expect(recommendedTreeStreamCap(Number.NaN, Number.NaN)).toBe(16);
    expect(recommendedTreeStreamCap(Number.POSITIVE_INFINITY, 2)).toBe(16);
    expect(hardTreeStreamCap(Number.NaN)).toBe(36);
    expect(hardTreeStreamCap(Number.POSITIVE_INFINITY)).toBe(36);

    expect(recommendedMetaDownloadStreamCap(Number.NaN, -3)).toBe(24);
    expect(hardMetaDownloadStreamCap(Number.NaN)).toBe(48);
    expect(autoMetaDownloadStreams(Number.NaN, Number.NaN, false, Number.NaN)).toBe(16);
    expect(autoMetaDownloadStreams(5, 1, false, Number.POSITIVE_INFINITY)).toBe(30);
    expect(autoMetaDownloadStreams(5, 1, false, -10)).toBe(30);

    expect(recommendedCloudWriteStreamCap(Number.NaN)).toBe(6);
    expect(hardCloudWriteStreamCap(Number.NaN)).toBe(8);
    expect(autoCloudWriteStreams(Number.NaN, Number.NaN)).toBe(4);
    expect(autoCloudWriteStreams(4, -2)).toBe(8);

    expect(formatPerAccountLoad(Number.NaN, 4)).toBe('0 流/号');
    expect(formatPerAccountLoad(-8, 4)).toBe('0 流/号');
    expect(formatPerAccountLoad(10, Number.NaN)).toBe('10 流/号');
  });
});
