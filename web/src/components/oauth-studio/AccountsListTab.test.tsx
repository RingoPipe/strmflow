import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import { drivesApi } from '../../api/drives';
import { makeAccount, makeConfig, makeDrive, makePool } from '../../test/fixtures';
import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { AccountsListTab } from './AccountsListTab';
import { useAccountListState } from './useAccountListState';
import * as useMediaQueryModule from '../../hooks/useMediaQuery';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';

interface HarnessProps {
  config?: AppConfig;
  accounts: GoogleAccount[];
  pools?: AccountPool[];
  accountHealth?: AccountHealthSnapshot[];
  drives?: DriveRecord[];
  onEditAccount?: (account: GoogleAccount) => void;
  onOpenDirectCleanup?: (targets: GoogleAccount[]) => void;
  onDiscoveredDrives?: (data: {
    accountId: string;
    email: string;
    shared_drives: Array<{ id: string; name: string }>;
  }) => void;
}

function AccountsListTabHarness({
  config = makeConfig(),
  accounts,
  pools = [],
  accountHealth = [],
  drives = [],
  onEditAccount = vi.fn(),
  onOpenDirectCleanup = vi.fn(),
  onDiscoveredDrives = vi.fn(),
}: HarnessProps) {
  const listState = useAccountListState(accounts, pools);
  return (
    <ConfirmProvider>
      <AccountsListTab
        config={config}
        accounts={accounts}
        pools={pools}
        accountHealth={accountHealth}
        drives={drives}
        listState={listState}
        onEditAccount={onEditAccount}
        onOpenDirectCleanup={onOpenDirectCleanup}
        onDiscoveredDrives={onDiscoveredDrives}
      />
    </ConfirmProvider>
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('AccountsListTab', () => {
  it('renders empty state and metric strip summary for empty account list', () => {
    render(<AccountsListTabHarness accounts={[]} />);

    expect(screen.getByText(/暂无授权账号/)).toBeInTheDocument();
    expect(screen.getByText('入池编排覆盖')).toBeInTheDocument();
  });

  it('supports filtering, empty-filter reset, header SA select-all, and batch cleanup bar', async () => {
    const user = userEvent.setup();
    const onOpenDirectCleanup = vi.fn();
    const oauth = makeAccount({ id: 'oauth-1', name: 'Primary OAuth', email: 'owner@example.com' });
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });
    const sa2 = makeAccount({
      id: 'sa-2',
      name: 'sf-sa-02',
      email: 'sf-sa-02@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });
    const pools = [makePool({ id: 'pool-1', name: 'Main Pool', account_ids: ['sa-1'] })];

    render(
      <AccountsListTabHarness
        accounts={[oauth, sa1, sa2]}
        pools={pools}
        onOpenDirectCleanup={onOpenDirectCleanup}
      />
    );

    // Search with no matches, then click reset filters
    await user.type(screen.getByLabelText('搜索备注、邮箱或 GCP 项目'), 'nonexistent');
    expect(
      screen.getByText('没有符合当前筛选条件的账号', { selector: 'span' })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '重置筛选条件' }));
    expect(screen.getByText('Primary OAuth')).toBeInTheDocument();

    // Select all paged SAs via header checkbox
    const selectAllCheckbox = screen.getByTitle('全选 / 取消本页 SA（用于联动清理流）');
    await user.click(selectAllCheckbox);
    expect(screen.getByText(/已选/)).toHaveTextContent('已选 2 个 SA');

    await user.click(screen.getByRole('button', { name: /联动清理流 \(2\)/ }));
    expect(onOpenDirectCleanup).toHaveBeenCalledWith([sa1, sa2]);

    await user.click(screen.getByRole('button', { name: '清空选择' }));
    expect(screen.queryByRole('button', { name: /联动清理流/ })).not.toBeInTheDocument();
  });

  it('handles scan drives success/error, health reset, and personal drive add/remove', async () => {
    const user = userEvent.setup();
    const onRefreshAll = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const onDiscoveredDrives = vi.fn();

    const oauth = makeAccount({
      id: 'oauth-1',
      name: 'Primary OAuth',
      email: 'owner@example.com',
    });
    const health: AccountHealthSnapshot[] = [
      {
        account_id: 'oauth-1',
        status: 'dead',
        inflight: 0,
        total_requests: 5,
        total_errors: 5,
        avg_latency_ms: 100,
        consecutive_failures: 5,
        cooldown_remaining_secs: 0,
        dead_reason: 'invalid_grant',
        denied_drives: [],
      },
    ];

    const discoverSpy = vi.spyOn(accountsApi, 'discoverDrives').mockResolvedValue({
      email: 'owner@example.com',
      shared_drives: [{ id: 'td-1', name: 'Media Drive' }],
    });
    const resetHealthSpy = vi
      .spyOn(accountsApi, 'resetAccountHealth')
      .mockResolvedValue({ ok: true });
    const saveDriveSpy = vi
      .spyOn(drivesApi, 'saveDrive')
      .mockResolvedValue(
        makeDrive({ drive_id: 'root', account_id: 'oauth-1', is_team_drive: false })
      );

    const { rerender } = render(
      <AccountsListTabHarness
        config={makeConfig({
          google: {
            proxy_url: '',
            qps_limit: 5,
            list_delay_ms: 0,
            personal_drive_alias: 'Custom Personal',
          },
        })}
        accounts={[oauth]}
        accountHealth={health}
        onDiscoveredDrives={onDiscoveredDrives}
      />
    );

    // Scan drives success
    await user.click(screen.getByRole('button', { name: '更多操作：Primary OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '扫描共享盘' }));
    await waitFor(() => {
      expect(discoverSpy).toHaveBeenCalledWith('oauth-1', { signal: expect.any(AbortSignal) });
    });
    expect(onDiscoveredDrives).toHaveBeenCalledWith({
      accountId: 'oauth-1',
      email: 'owner@example.com',
      shared_drives: [{ id: 'td-1', name: 'Media Drive' }],
    });

    // Scan drives failure
    discoverSpy.mockRejectedValueOnce(new Error('quota exceeded'));
    await user.click(screen.getByRole('button', { name: '更多操作：Primary OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '扫描共享盘' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'quota exceeded' })
      );
    });

    // Reset health
    await user.click(screen.getByTitle('重置冷却/异常状态'));
    await waitFor(() => {
      expect(resetHealthSpy).toHaveBeenCalledWith('oauth-1');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已重置「Primary OAuth」的调度状态' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Add personal drive
    await user.click(screen.getByRole('button', { name: '更多操作：Primary OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '挂载个人盘' }));
    await waitFor(() => {
      expect(saveDriveSpy).toHaveBeenCalledWith({
        drive_id: 'root',
        account_id: 'oauth-1',
        drive_name: 'Custom Personal',
        is_team_drive: false,
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已添加个人云端硬盘' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(2);

    // Remove personal drive with confirm dialog
    const personalDrive = makeDrive({
      drive_id: 'root',
      account_id: 'oauth-1',
      drive_name: 'Custom Personal',
      is_team_drive: false,
    });
    const deleteDriveSpy = vi.spyOn(drivesApi, 'deleteDrive').mockResolvedValue({ ok: true });

    rerender(<AccountsListTabHarness accounts={[oauth]} drives={[personalDrive]} />);

    await user.click(screen.getByRole('button', { name: '更多操作：Primary OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除个人盘' }));
    expect(screen.getByRole('heading', { level: 2, name: '移除个人盘' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认移除' }));
    await waitFor(() => {
      expect(deleteDriveSpy).toHaveBeenCalledWith('root');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已取消添加个人云端硬盘' })
    );
  });

  it('confirms before deleting an account and supports cancelling deletion', async () => {
    const user = userEvent.setup();
    const onRefreshAll = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const deleteAccountSpy = vi.spyOn(accountsApi, 'deleteAccount').mockResolvedValue({ ok: true });
    const oauth = makeAccount({ id: 'oauth-1', name: 'Disposable OAuth' });

    render(<AccountsListTabHarness accounts={[oauth]} />);

    // Cancel first
    await user.click(screen.getByRole('button', { name: '更多操作：Disposable OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除本地账号' }));
    expect(screen.getByText('删除本地账号')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(deleteAccountSpy).not.toHaveBeenCalled();

    // Confirm second
    await user.click(screen.getByRole('button', { name: '更多操作：Disposable OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除本地账号' }));
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(deleteAccountSpy).toHaveBeenCalledWith('oauth-1');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '账号已删除并从号池移出' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('catches errors from reset health and delete account and reports error toasts', async () => {
    const user = userEvent.setup();
    const oauth = makeAccount({ id: 'oauth-err', name: 'Broken OAuth' });
    const health: AccountHealthSnapshot[] = [
      {
        account_id: 'oauth-err',
        status: 'dead',
        inflight: 0,
        total_requests: 1,
        total_errors: 1,
        avg_latency_ms: 50,
        consecutive_failures: 1,
        cooldown_remaining_secs: 0,
        dead_reason: 'invalid_grant',
        denied_drives: [],
      },
    ];
    vi.spyOn(accountsApi, 'resetAccountHealth').mockRejectedValueOnce(new Error('重置状态失败'));
    vi.spyOn(accountsApi, 'deleteAccount').mockRejectedValueOnce(new Error('删除账号失败'));

    render(<AccountsListTabHarness accounts={[oauth]} accountHealth={health} />);

    await user.click(screen.getByTitle('重置冷却/异常状态'));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '重置状态失败' })
      );
    });

    await user.click(screen.getByRole('button', { name: '更多操作：Broken OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除本地账号' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '删除账号失败' })
      );
    });
  });

  it('excludes restricted, legacy denied-drive, and disabled accounts from healthy KPI and surfaces restricted counts', () => {
    const healthyAcc = makeAccount({ id: 'acc-ok', name: 'Healthy SA' });
    const restrictedAcc = makeAccount({ id: 'acc-rest', name: 'Restricted SA' });
    const legacyDeniedAcc = makeAccount({ id: 'acc-legacy', name: 'Legacy Denied SA' });
    const disabledAcc = makeAccount({ id: 'acc-dis', name: 'Disabled SA', enabled: false });

    const health: AccountHealthSnapshot[] = [
      {
        account_id: 'acc-ok',
        status: 'healthy',
        inflight: 0,
        total_requests: 10,
        total_errors: 0,
        avg_latency_ms: 40,
        consecutive_failures: 0,
        cooldown_remaining_secs: 0,
        dead_reason: null,
        denied_drives: [],
      },
      {
        account_id: 'acc-rest',
        status: 'restricted',
        inflight: 0,
        total_requests: 10,
        total_errors: 1,
        avg_latency_ms: 45,
        consecutive_failures: 0,
        cooldown_remaining_secs: 0,
        dead_reason: null,
        denied_drives: ['td-1'],
      },
      {
        account_id: 'acc-legacy',
        status: 'healthy',
        inflight: 0,
        total_requests: 8,
        total_errors: 1,
        avg_latency_ms: 50,
        consecutive_failures: 0,
        cooldown_remaining_secs: 0,
        dead_reason: null,
        denied_drives: ['td-2'],
      },
      {
        account_id: 'acc-dis',
        status: 'disabled',
        inflight: 0,
        total_requests: 0,
        total_errors: 0,
        avg_latency_ms: 0,
        consecutive_failures: 0,
        cooldown_remaining_secs: 0,
        dead_reason: null,
        denied_drives: [],
      },
    ];

    render(
      <AccountsListTabHarness
        accounts={[healthyAcc, restrictedAcc, legacyDeniedAcc, disabledAcc]}
        accountHealth={health}
      />
    );

    expect(screen.getByText('1 / 4')).toBeInTheDocument();
    expect(screen.getByText('25')).toBeInTheDocument();
    expect(
      screen.getByRole('img', { name: '1 健康 · 2 受限 · 0 冷却 · 0 失效 · 1 停用' })
    ).toBeInTheDocument();
    expect(screen.getByText('异常 / 受限凭证')).toBeInTheDocument();
    expect(screen.getByText('冷却 0 · 受限 2 · 失效 0')).toBeInTheDocument();
  });

  it('announces filtered account counts when typing in AccountsListTab without losing focus', async () => {
    const user = userEvent.setup();
    const oauth = makeAccount({ id: 'oauth-1', name: 'Primary OAuth', email: 'owner@example.com' });
    const sa = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
    });

    render(<AccountsListTabHarness accounts={[oauth, sa]} />);

    const input = screen.getByLabelText('搜索备注、邮箱或 GCP 项目');
    const filterBar = input.parentElement?.parentElement;
    expect(filterBar).not.toBeNull();
    const liveRegion = filterBar!.querySelector('[role="status"]');
    expect(liveRegion).not.toBeNull();
    expect(liveRegion).toHaveTextContent('');

    await user.type(input, 'Primary');

    await waitFor(() => {
      expect(liveRegion).toHaveTextContent('当前显示 1 个授权账号');
    });
    expect(document.activeElement).toBe(input);
  });

  it('switches to AccountsMobileList when useIsMobile returns true and triggers single-SA cleanup', async () => {
    const user = userEvent.setup();
    vi.spyOn(useMediaQueryModule, 'useIsMobile').mockReturnValue(true);
    const onOpenDirectCleanup = vi.fn();
    const sa = makeAccount({
      id: 'sa-mobile-1',
      name: 'sf-sa-mobile',
      auth_type: 'service_account',
      sa_project_id: 'proj-m',
    });

    render(<AccountsListTabHarness accounts={[sa]} onOpenDirectCleanup={onOpenDirectCleanup} />);

    expect(screen.getByTestId('account-mobile-card-sa-mobile-1')).toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多操作：sf-sa-mobile' }));
    await user.click(await screen.findByRole('menuitem', { name: /清理流/ }));
    expect(onOpenDirectCleanup).toHaveBeenCalledWith([sa]);
  });

  it('handles personal drive cancellation, default alias fallback, and API errors', async () => {
    const user = userEvent.setup();
    const oauth = makeAccount({ id: 'oauth-p', name: 'Personal OAuth' });
    const personalDrive = makeDrive({
      drive_id: 'root',
      account_id: 'oauth-p',
      drive_name: '我的云端硬盘',
      is_team_drive: false,
    });
    const saveDriveSpy = vi
      .spyOn(drivesApi, 'saveDrive')
      .mockRejectedValueOnce(new Error('挂载失败'));
    const deleteDriveSpy = vi
      .spyOn(drivesApi, 'deleteDrive')
      .mockRejectedValueOnce(new Error('移除失败'));

    const { rerender } = render(
      <AccountsListTabHarness
        config={makeConfig({
          google: {
            proxy_url: '',
            qps_limit: 5,
            list_delay_ms: 0,
            personal_drive_alias: '',
          },
        })}
        accounts={[oauth]}
      />
    );

    // Fallback alias and error toast when saveDrive fails
    await user.click(screen.getByRole('button', { name: '更多操作：Personal OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '挂载个人盘' }));
    await waitFor(() => {
      expect(saveDriveSpy).toHaveBeenCalledWith({
        drive_id: 'root',
        account_id: 'oauth-p',
        drive_name: '我的云端硬盘',
        is_team_drive: false,
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '挂载失败' })
    );

    // Cancel personal drive removal
    rerender(<AccountsListTabHarness accounts={[oauth]} drives={[personalDrive]} />);
    await user.click(screen.getByRole('button', { name: '更多操作：Personal OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除个人盘' }));
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(deleteDriveSpy).not.toHaveBeenCalled();

    // Confirm personal drive removal when deleteDrive rejects
    await user.click(screen.getByRole('button', { name: '更多操作：Personal OAuth' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除个人盘' }));
    await user.click(screen.getByRole('button', { name: '确认移除' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '移除失败' })
      );
    });
  });

  it('sets indeterminate/mixed state on header SA select-all for partial selection and passes axe audit', async () => {
    const user = userEvent.setup();
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });
    const sa2 = makeAccount({
      id: 'sa-2',
      name: 'sf-sa-02',
      email: 'sf-sa-02@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });

    const { container } = render(<AccountsListTabHarness accounts={[sa1, sa2]} />);

    const selectAll = screen.getByLabelText('全选本页 SA 账号') as HTMLInputElement;
    expect(selectAll.indeterminate).toBe(false);
    expect(selectAll).not.toHaveAttribute('aria-checked', 'mixed');

    await user.click(screen.getByLabelText('选择 Service Account sf-sa-01'));
    expect(selectAll.indeterminate).toBe(true);
    expect(selectAll).toHaveAttribute('aria-checked', 'mixed');
    expect(screen.getByText('已选 1 个 SA')).toHaveAttribute('aria-live', 'polite');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
