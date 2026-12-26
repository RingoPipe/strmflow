import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types/accounts';
import { InvalidAccountAuditModal } from './InvalidAccountAuditModal';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import {
  auditStatusBadge,
  buildCleanupConfirmMessage,
  buildCleanupSuccessMessage,
  filterAuditItems,
  getAuditFilterTabs,
  getDefaultAuditFilterMode,
  pickAutoSelectableDeadAccountIds,
  type AccountAuditItem,
} from './auditHelpers';
import { getToasts } from '../../../stores/toastStore';

function makeAuditItem(overrides: Partial<AccountAuditItem> = {}): AccountAuditItem {
  return {
    account_id: 'acc-1',
    name: 'Account 1',
    email: 'acc1@example.com',
    auth_type: 'oauth',
    sa_project_id: '',
    enabled: true,
    status: 'ok',
    latency_ms: 42,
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

function makeCleanupResp(
  overrides: Partial<CleanupInvalidAccountsResp> = {}
): CleanupInvalidAccountsResp {
  return {
    ok: true,
    mode: 'delete_accounts',
    deleted_count: 1,
    removed_from_pool: 0,
    dangling_pruned: 0,
    skipped_bound: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('auditHelpers', () => {
  it('returns localized badge metadata for known and fallback statuses', () => {
    expect(auditStatusBadge('ok').label).toBe('正常');
    expect(auditStatusBadge('dead').label).toBe('确定失效');
    expect(auditStatusBadge('no_drive_access').label).toBe('无网盘权限');
    expect(auditStatusBadge('transient_error').label).toBe('临时异常');
    expect(auditStatusBadge('custom_state').label).toBe('custom_state');
    expect(auditStatusBadge('').label).toBe('未知');
  });

  it('picks only non-primary dead accounts for auto-selection', () => {
    const audit = makeAuditResp({
      items: [
        makeAuditItem({ account_id: 'dead-sa', status: 'dead', is_drive_primary: false }),
        makeAuditItem({ account_id: 'dead-primary', status: 'dead', is_drive_primary: true }),
        makeAuditItem({ account_id: 'no-drive', status: 'no_drive_access' }),
        makeAuditItem({ account_id: 'ok-acc', status: 'ok' }),
      ],
    });
    expect(pickAutoSelectableDeadAccountIds(audit)).toEqual(['dead-sa']);
  });

  it('chooses default filter mode and filters items across all modes', () => {
    const healthyAudit = makeAuditResp({ total: 1, ok_count: 1 });
    expect(getDefaultAuditFilterMode(healthyAudit)).toBe('all');

    const mixedAudit = makeAuditResp({
      total: 4,
      ok_count: 1,
      dead_count: 1,
      no_drive_count: 1,
      transient_count: 1,
      items: [
        makeAuditItem({ account_id: 'a-ok', status: 'ok' }),
        makeAuditItem({ account_id: 'a-dead', status: 'dead' }),
        makeAuditItem({ account_id: 'a-nodrive', status: 'no_drive_access' }),
        makeAuditItem({ account_id: 'a-trans', status: 'transient_error' }),
      ],
    });

    expect(getDefaultAuditFilterMode(mixedAudit)).toBe('abnormal');
    expect(filterAuditItems(null, 'all')).toEqual([]);
    expect(filterAuditItems(mixedAudit, 'abnormal').map((i) => i.account_id)).toEqual([
      'a-dead',
      'a-nodrive',
      'a-trans',
    ]);
    expect(filterAuditItems(mixedAudit, 'dead').map((i) => i.account_id)).toEqual(['a-dead']);
    expect(filterAuditItems(mixedAudit, 'no_drive').map((i) => i.account_id)).toEqual([
      'a-nodrive',
    ]);
    expect(filterAuditItems(mixedAudit, 'all')).toHaveLength(4);
    expect(getAuditFilterTabs(mixedAudit).map((t) => [t.key, t.cnt])).toEqual([
      ['abnormal', 3],
      ['dead', 1],
      ['no_drive', 1],
      ['all', 4],
    ]);
  });

  it('builds cleanup confirmation and success messages with optional dangling suffix', () => {
    expect(
      buildCleanupConfirmMessage({
        cleanupMode: 'remove_from_pool',
        poolName: 'Main Pool',
        selectedCount: 2,
        danglingCount: 1,
      })
    ).toBe('确认从号池「Main Pool」移出所选 2 个账号？（同步清理 1 条悬空引用）');

    expect(
      buildCleanupConfirmMessage({
        cleanupMode: 'delete_accounts',
        poolName: '',
        selectedCount: 3,
        danglingCount: 0,
      })
    ).toBe('确认彻底删除本地所选 3 个账号（同时自动移出所有所属号池，不动云端文件）？');

    expect(
      buildCleanupSuccessMessage(
        'remove_from_pool',
        makeCleanupResp({ removed_from_pool: 2, dangling_pruned: 3 })
      )
    ).toBe('已从号池移出 2 个无效账号，清理 3 条悬空引用');

    expect(
      buildCleanupSuccessMessage(
        'delete_accounts',
        makeCleanupResp({ deleted_count: 4, dangling_pruned: 0 })
      )
    ).toBe('已删除 4 个无效本地账号');
  });
});

describe('InvalidAccountAuditModal', () => {
  it('auto-selects non-primary dead accounts, locks primary drive accounts, and filters rows', async () => {
    const user = userEvent.setup();
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValue(
      makeAuditResp({
        total: 3,
        ok_count: 1,
        dead_count: 2,
        items: [
          makeAuditItem({
            account_id: 'sa-dead',
            name: 'Dead SA',
            email: 'dead@proj.iam.gserviceaccount.com',
            auth_type: 'service_account',
            status: 'dead',
            reason: 'invalid_grant',
            pool_names: ['Pool A'],
          }),
          makeAuditItem({
            account_id: 'oauth-primary',
            name: 'Primary OAuth',
            email: 'primary@example.com',
            auth_type: 'oauth',
            status: 'dead',
            is_drive_primary: true,
            bound_drives: ['Movies'],
            reason: 'token revoked',
          }),
          makeAuditItem({
            account_id: 'oauth-ok',
            name: 'Healthy OAuth',
            email: 'ok@example.com',
            status: 'ok',
          }),
        ],
      })
    );

    render(
      <ConfirmProvider>
        <InvalidAccountAuditModal
          onClose={vi.fn()}
          onCleaned={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Dead SA')).toBeInTheDocument();
    expect(screen.getByText('Primary OAuth')).toBeInTheDocument();
    expect(screen.queryByText('Healthy OAuth')).not.toBeInTheDocument();

    const checkboxes = screen.getAllByRole('checkbox');
    expect(checkboxes[0]).toBeChecked();
    expect(checkboxes[1]).toBeDisabled();
    expect(checkboxes[1]).not.toBeChecked();

    await user.click(screen.getByRole('button', { name: '清空勾选' }));
    expect(screen.getByRole('button', { name: /清理所选账号 \(0\)/ })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '全选确定失效' }));
    expect(screen.getByRole('button', { name: /清理所选账号 \(1\)/ })).toBeEnabled();

    await user.click(screen.getByRole('button', { name: /全部 3/ }));
    expect(screen.getByText('Healthy OAuth')).toBeInTheDocument();
  });

  it('executes pool cleanup after confirmation, notifies, refreshes, and re-audits', async () => {
    const user = userEvent.setup();
    const onCleaned = vi.fn().mockResolvedValue(undefined);
    const auditSpy = vi
      .spyOn(accountsApi, 'auditAccounts')
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-1',
          pool_name: 'Main Pool',
          total: 1,
          dead_count: 1,
          dangling_account_ids: ['gone-1'],
          items: [
            makeAuditItem({
              account_id: 'sa-dead',
              name: 'Dead SA',
              auth_type: 'service_account',
              status: 'dead',
            }),
          ],
        })
      )
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-1',
          pool_name: 'Main Pool',
          total: 0,
        })
      );
    const cleanupSpy = vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockResolvedValue(
      makeCleanupResp({
        mode: 'remove_from_pool',
        deleted_count: 0,
        removed_from_pool: 1,
        dangling_pruned: 1,
      })
    );

    render(
      <ConfirmProvider>
        <InvalidAccountAuditModal
          poolId="pool-1"
          poolName="Main Pool"
          onClose={vi.fn()}
          onCleaned={onCleaned}
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText(/无效账号巡检与清理 · 号池「Main Pool」/)).toBeInTheDocument();
    expect(screen.getByRole('combobox')).toHaveValue('remove_from_pool');

    await user.click(screen.getByRole('button', { name: /移出号池 \(1\)/ }));
    await user.click(await screen.findByRole('button', { name: '确认执行' }));

    await waitFor(() => {
      expect(cleanupSpy).toHaveBeenCalledWith({
        account_ids: ['sa-dead'],
        pool_id: 'pool-1',
        mode: 'remove_from_pool',
        prune_dangling_refs: true,
        allow_bound_drives: false,
      });
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '已从号池移出 1 个无效账号，清理 1 条悬空引用',
      })
    );
    expect(onCleaned).toHaveBeenCalledTimes(1);
    expect(auditSpy).toHaveBeenCalledTimes(2);
  });

  it('prunes dangling references without confirmation when no accounts are selected', async () => {
    const user = userEvent.setup();
    const onCleaned = vi.fn().mockResolvedValue(undefined);
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValue(
      makeAuditResp({
        total: 0,
        dangling_account_ids: ['dangling-1'],
      })
    );
    const cleanupSpy = vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockResolvedValue(
      makeCleanupResp({
        deleted_count: 0,
        removed_from_pool: 0,
        dangling_pruned: 1,
      })
    );

    render(
      <ConfirmProvider>
        <InvalidAccountAuditModal onClose={vi.fn()} onCleaned={onCleaned} />
      </ConfirmProvider>
    );

    const cleanupBtn = await screen.findByRole('button', { name: /清理所选账号 \(0\)/ });
    expect(cleanupBtn).toBeEnabled();

    await user.click(cleanupBtn);
    await waitFor(() => {
      expect(cleanupSpy).toHaveBeenCalledWith({
        account_ids: [],
        pool_id: '',
        mode: 'delete_accounts',
        prune_dangling_refs: true,
        allow_bound_drives: false,
      });
    });
  });

  it('notifies errors, renders alert fallback, and supports retrying when auditAccounts rejects', async () => {
    const user = userEvent.setup();
    const auditSpy = vi
      .spyOn(accountsApi, 'auditAccounts')
      .mockRejectedValueOnce(new Error('audit service down'))
      .mockResolvedValueOnce(makeAuditResp({ total: 0 }));

    render(
      <ConfirmProvider>
        <InvalidAccountAuditModal
          onClose={vi.fn()}
          onCleaned={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'audit service down' })
      );
    });

    const alertFallback = screen.getByRole('alert');
    expect(alertFallback).toHaveTextContent(
      '未能获取账号巡检结果，请检查网络连接或后端状态后重试。'
    );

    await user.click(screen.getByRole('button', { name: /重新检测/ }));
    await waitFor(() => {
      expect(auditSpy).toHaveBeenCalledTimes(2);
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('renders 5 KPI skeletons and 6x5 table skeleton rows while initial audit is loading', async () => {
    let resolveAudit!: (resp: AccountAuditResp) => void;
    vi.spyOn(accountsApi, 'auditAccounts').mockImplementation(
      () =>
        new Promise<AccountAuditResp>((resolve) => {
          resolveAudit = resolve;
        })
    );

    render(
      <ConfirmProvider>
        <InvalidAccountAuditModal
          onClose={vi.fn()}
          onCleaned={vi.fn().mockResolvedValue(undefined)}
        />
      </ConfirmProvider>
    );

    const loadingStatus = await screen.findByText(/正在并发实测每个账号的 Google 令牌签发状态/);
    expect(loadingStatus).toHaveAttribute('role', 'status');
    expect(loadingStatus).toHaveAttribute('aria-live', 'polite');
    expect(loadingStatus.querySelector('table')).toBeNull();
    expect(loadingStatus.querySelector('[role="status"]')).toBeNull();
    const kpiStatuses = screen.getAllByText('正在加载巡检汇总...');
    expect(kpiStatuses).toHaveLength(5);
    expect(screen.getByText('正在并发实测账号凭证...')).toBeInTheDocument();

    const table = screen.getByRole('table');
    const tbody = table.querySelector('tbody');
    expect(tbody).toHaveClass('sf-tbody');
    const skeletonRows = tbody?.querySelectorAll('tr[aria-hidden="true"]') ?? [];
    expect(skeletonRows).toHaveLength(6);
    expect(skeletonRows[0]?.querySelectorAll('td')).toHaveLength(5);

    resolveAudit(makeAuditResp({ total: 0 }));
    await waitFor(() => {
      expect(screen.queryByText('正在并发实测账号凭证...')).not.toBeInTheDocument();
    });
  });
});
