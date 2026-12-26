import { describe, expect, it } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import {
  buildHealthMap,
  buildPooledAccountIdSet,
  buildVisiblePageNumbers,
  filterAccountsList,
  findPersonalDrive,
} from './accountListHelpers';

describe('accountListHelpers', () => {
  it('filters accounts by auth type, pool membership, unpooled state, and search query', () => {
    const oauth = makeAccount({
      id: 'acc-1',
      name: 'Drive Owner',
      email: 'owner@example.com',
      auth_type: 'oauth',
    });
    const saPooled = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj-alpha.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-alpha',
    });
    const saUnpooled = makeAccount({
      id: 'sa-2',
      name: 'sf-sa-02',
      email: 'sf-sa-02@proj-beta.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-beta',
    });
    const accounts = [oauth, saPooled, saUnpooled];
    const pools = [makePool({ id: 'pool-1', name: 'Alpha Pool', account_ids: ['sa-1'] })];
    const pooledSet = buildPooledAccountIdSet(pools);

    expect(
      filterAccountsList(accounts, {
        typeFilter: 'oauth',
        poolFilter: 'all',
        search: '',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['acc-1']);

    expect(
      filterAccountsList(accounts, {
        typeFilter: 'sa',
        poolFilter: 'pool-1',
        search: '',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['sa-1']);

    expect(
      filterAccountsList(accounts, {
        typeFilter: 'all',
        poolFilter: '__unpooled__',
        search: '',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['acc-1', 'sa-2']);

    expect(
      filterAccountsList(accounts, {
        typeFilter: 'all',
        poolFilter: 'all',
        search: 'PROJ-BETA',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['sa-2']);

    // Unknown pool filter ID does not crash and falls through without pool restriction
    expect(
      filterAccountsList(accounts, {
        typeFilter: 'all',
        poolFilter: 'missing-pool',
        search: '',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['acc-1', 'sa-1', 'sa-2']);

    // Accounts with empty name, email, and project ID do not throw during search
    const blankAccount = makeAccount({
      id: 'blank-1',
      name: '',
      email: '',
      sa_project_id: '',
    });
    expect(
      filterAccountsList([blankAccount, oauth], {
        typeFilter: 'all',
        poolFilter: 'all',
        search: 'owner',
        pools,
        pooledAccountIdSet: pooledSet,
      }).map((a) => a.id)
    ).toEqual(['acc-1']);
  });

  it('builds compact visible page numbers with ellipsis for large page counts', () => {
    expect(buildVisiblePageNumbers(0, 1)).toEqual([]);
    expect(buildVisiblePageNumbers(-3, 1)).toEqual([]);
    expect(buildVisiblePageNumbers(5, 3)).toEqual([1, 2, 3, 4, 5]);
    expect(buildVisiblePageNumbers(10, 0)).toEqual([1, 2, 'ellipsis', 10]);
    expect(buildVisiblePageNumbers(10, 1)).toEqual([1, 2, 'ellipsis', 10]);
    expect(buildVisiblePageNumbers(10, 5)).toEqual([1, 'ellipsis', 4, 5, 6, 'ellipsis', 10]);
    expect(buildVisiblePageNumbers(10, 10)).toEqual([1, 'ellipsis', 9, 10]);
    expect(buildVisiblePageNumbers(10, 99)).toEqual([1, 'ellipsis', 9, 10]);
  });

  it('indexes account health snapshots and locates personal root drives', () => {
    const map = buildHealthMap([
      {
        account_id: 'acc-1',
        status: 'cooling',
        inflight: 0,
        total_requests: 10,
        total_errors: 2,
        avg_latency_ms: 120,
        consecutive_failures: 2,
        cooldown_remaining_secs: 30,
        dead_reason: null,
        denied_drives: [],
      },
    ]);
    expect(map.get('acc-1')?.status).toBe('cooling');

    const drives = [
      makeDrive({ drive_id: 'td-1', account_id: 'acc-1', is_team_drive: true }),
      makeDrive({ drive_id: 'root', account_id: 'acc-1', is_team_drive: false }),
    ];
    expect(findPersonalDrive(drives, 'acc-1')?.drive_id).toBe('root');
    expect(findPersonalDrive(drives, 'acc-2')).toBeUndefined();
  });
});
