import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import type { AccountAuditResp } from '../../../types';
import { ConfirmProvider } from '../../UiPrimitives';
import type { AccountAuditItem } from './auditHelpers';
import { useInvalidAccountAudit } from './useInvalidAccountAudit';

function makeAuditItem(overrides: Partial<AccountAuditItem> = {}): AccountAuditItem {
  return {
    account_id: 'acc-1',
    name: 'Account 1',
    email: 'acc1@example.com',
    auth_type: 'oauth',
    sa_project_id: '',
    enabled: true,
    status: 'ok',
    latency_ms: 35,
    reason: 'OK',
    pool_names: [],
    bound_drives: [],
    is_drive_primary: false,
    ...overrides,
  };
}

function makeAuditResp(overrides: Partial<AccountAuditResp> = {}): AccountAuditResp {
  return {
    pool_id: '',
    pool_name: '',
    total: 0,
    ok_count: 0,
    dead_count: 0,
    no_drive_count: 0,
    transient_count: 0,
    dangling_account_ids: [],
    items: [],
    ...overrides,
  };
}

const wrapper = ({ children }: { children: ReactNode }) => (
  <ConfirmProvider>{children}</ConfirmProvider>
);

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useInvalidAccountAudit', () => {
  it('audits on mount, sets filterMode to all when healthy, and re-audits when poolId changes', async () => {
    const auditSpy = vi
      .spyOn(accountsApi, 'auditAccounts')
      .mockResolvedValueOnce(
        makeAuditResp({
          total: 1,
          ok_count: 1,
          items: [makeAuditItem({ account_id: 'ok-1', status: 'ok' })],
        })
      )
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-2',
          pool_name: 'Pool 2',
          total: 2,
          ok_count: 1,
          dead_count: 1,
          items: [
            makeAuditItem({ account_id: 'ok-1', status: 'ok' }),
            makeAuditItem({ account_id: 'dead-1', status: 'dead' }),
          ],
        })
      );

    const notify = vi.fn();
    const onCleaned = vi.fn().mockResolvedValue(undefined);

    const { result, rerender } = renderHook(
      ({ poolId, poolName }: { poolId: string; poolName: string }) =>
        useInvalidAccountAudit({ poolId, poolName, onCleaned, notify }),
      {
        initialProps: { poolId: '', poolName: '' },
        wrapper,
      }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(auditSpy).toHaveBeenCalledWith('');
    expect(result.current.filterMode).toBe('all');
    expect(result.current.cleanupMode).toBe('delete_accounts');
    expect(result.current.selectedIds).toEqual([]);
    expect(result.current.canExecute).toBe(false);

    rerender({ poolId: 'pool-2', poolName: 'Pool 2' });

    await waitFor(() => {
      expect(auditSpy).toHaveBeenCalledWith('pool-2');
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.filterMode).toBe('abnormal');
    expect(result.current.selectedIds).toEqual(['dead-1']);
    expect(result.current.canExecute).toBe(true);
  });

  it('toggles account selection without duplicates and supports clearSelection and selectAllDead', async () => {
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        total: 3,
        dead_count: 2,
        ok_count: 1,
        items: [
          makeAuditItem({ account_id: 'dead-1', status: 'dead', is_drive_primary: false }),
          makeAuditItem({ account_id: 'dead-primary', status: 'dead', is_drive_primary: true }),
          makeAuditItem({ account_id: 'ok-1', status: 'ok' }),
        ],
      })
    );

    const { result } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: 'pool-1',
          poolName: 'Main Pool',
          onCleaned: vi.fn().mockResolvedValue(undefined),
          notify: vi.fn(),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.cleanupMode).toBe('remove_from_pool');
    expect(result.current.selectedIds).toEqual(['dead-1']);

    act(() => {
      result.current.toggleAccountSelection('dead-1', true);
    });
    expect(result.current.selectedIds).toEqual(['dead-1']);

    act(() => {
      result.current.toggleAccountSelection('ok-1', true);
    });
    expect(result.current.selectedIds).toEqual(['dead-1', 'ok-1']);

    act(() => {
      result.current.toggleAccountSelection('dead-1', false);
    });
    expect(result.current.selectedIds).toEqual(['ok-1']);

    act(() => {
      result.current.clearSelection();
    });
    expect(result.current.selectedIds).toEqual([]);

    act(() => {
      result.current.selectAllDead();
    });
    expect(result.current.selectedIds).toEqual(['dead-1']);
  });

  it('surfaces cleanup API errors via notify and resets cleaning state', async () => {
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        total: 0,
        dangling_account_ids: ['dangling-1'],
      })
    );
    vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockRejectedValueOnce(
      new Error('cleanup failed')
    );

    const notify = vi.fn();
    const onCleaned = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: '',
          poolName: '',
          onCleaned,
          notify,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.hasDangling).toBe(true);
    expect(result.current.canExecute).toBe(true);

    await act(async () => {
      await result.current.handleExecuteCleanup();
    });

    expect(notify).toHaveBeenCalledWith('error', 'cleanup failed');
    expect(result.current.cleaning).toBe(false);
    expect(onCleaned).not.toHaveBeenCalled();
  });
});
