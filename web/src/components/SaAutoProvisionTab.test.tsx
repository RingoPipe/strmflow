import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { getToasts } from '../stores/toastStore';
import { installFetchRouter, makeAccount, makeDrive, makePool } from '../test/fixtures';
import { fetchMock } from '../test/setup';
import type { SaProvisionRunReport } from '../types/accounts';
import { CopySaEmailsBox, GcpApiEnableCard, SaAutoProvisionTab } from './SaAutoProvisionTab';

function makeGcpAccount(overrides: Partial<ReturnType<typeof makeAccount>> = {}) {
  return makeAccount({
    id: 'acc-gcp-1',
    name: 'GCP Builder',
    email: 'builder@example.com',
    auth_type: 'oauth',
    client_id: '1234567890-abc.apps.googleusercontent.com',
    oauth_scopes:
      'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
    ...overrides,
  });
}

function makeProvisionReport(overrides: Partial<SaProvisionRunReport> = {}): SaProvisionRunReport {
  return {
    project_id: 'proj-alpha',
    pool_id: 'pool-alpha',
    auth_mode: 'direct_sa',
    created_sa_count: 2,
    created_sa_emails: [
      'sf-sa-1@proj-alpha.iam.gserviceaccount.com',
      'sf-sa-2@proj-alpha.iam.gserviceaccount.com',
    ],
    target_sa_emails: [
      'sf-sa-1@proj-alpha.iam.gserviceaccount.com',
      'sf-sa-2@proj-alpha.iam.gserviceaccount.com',
    ],
    group_email: '',
    group_members_added: 0,
    group_members_skipped: 0,
    drive_perms_created: 2,
    drive_perms_updated: 0,
    drive_perms_skipped: 0,
    cancelled: false,
    duration_ms: 180,
    steps: [{ stage: 'create_sas', ok: true, message: '已签发 2 个 SA 密钥并授权' }],
    errors: [],
    ...overrides,
  };
}

describe('SaAutoProvisionTab', () => {
  it('re-exports CopySaEmailsBox and GcpApiEnableCard helpers', () => {
    expect(CopySaEmailsBox).toBeTypeOf('function');
    expect(GcpApiEnableCard).toBeTypeOf('function');
  });

  it('forwards toolbar OAuth shortcut actions and toggles/dismisses host API guidance', async () => {
    const user = userEvent.setup();
    const onOpenAddOAuth = vi.fn();
    const account = makeGcpAccount();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });
    const pool = makePool({ id: 'pool-1', name: 'Main Pool' });

    installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
    });

    const { container } = render(
      <SaAutoProvisionTab
        accounts={[account]}
        pools={[pool]}
        drives={[drive]}
        onOpenAddOAuth={onOpenAddOAuth}
      />
    );

    await user.click(screen.getByRole('button', { name: '+ 授权 GCP 建号账号' }));
    await user.click(screen.getByRole('button', { name: '+ 授权域名群组管理员' }));
    await user.click(screen.getByRole('button', { name: '+ 授权共享盘管理员' }));

    expect(onOpenAddOAuth).toHaveBeenNthCalledWith(1, 'gcp_sa_builder');
    expect(onOpenAddOAuth).toHaveBeenNthCalledWith(2, 'org_group_admin');
    expect(onOpenAddOAuth).toHaveBeenNthCalledWith(3, 'readwrite');

    const apiCheckBtn = screen.getByRole('button', { name: /API 检查/ });
    expect(apiCheckBtn).toHaveAttribute('aria-expanded', 'false');

    await user.click(apiCheckBtn);
    expect(apiCheckBtn).toHaveAttribute('aria-expanded', 'true');
    const dismissBtn = await screen.findByRole('button', { name: '收起' });
    await user.click(dismissBtn);
    expect(apiCheckBtn).toHaveAttribute('aria-expanded', 'false');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders cleanly with empty accounts, pools, and drives', async () => {
    installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
    });

    const { container } = render(
      <SaAutoProvisionTab accounts={[]} pools={[]} drives={[]} onOpenAddOAuth={vi.fn()} />
    );

    await waitFor(() => {
      const scanBtn = screen.getByRole('button', { name: '从共享盘反查已有群' });
      expect(scanBtn.querySelector('.animate-spin')).toBeNull();
    });

    expect(screen.getByText('通过官方 REST API 自动签发 SA 并归入号池')).toBeInTheDocument();
    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveAttribute('aria-live', 'polite');
    expect(liveStatus).toHaveAttribute('aria-atomic', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SaProvisionReceipt and announces in-progress and summary states via visually-hidden LiveStatus', async () => {
    const user = userEvent.setup();
    const account = makeGcpAccount();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });
    let resolveRun: ((report: SaProvisionRunReport) => void) | null = null;

    installFetchRouter({
      'GET /api/accounts': () => [account],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/sa-provision/free-groups': () => [],
      'GET /api/sa-provision/gcp-projects': () => [
        {
          project_id: 'proj-alpha',
          name: 'Alpha Project',
          project_number: '998877',
          existing_sa_count: 1,
        },
      ],
      'POST /api/sa-provision/run': () =>
        new Promise<SaProvisionRunReport>((resolve) => {
          resolveRun = resolve;
        }),
    });

    const { container } = render(
      <SaAutoProvisionTab
        accounts={[account]}
        pools={[]}
        drives={[drive]}
        onOpenAddOAuth={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /读取 GCP 项目/ }));
    expect(await screen.findByRole('option', { name: /proj-alpha/ })).toBeInTheDocument();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已读取 1 个活跃 GCP 项目' })
    );

    await user.click(screen.getByLabelText(/管理员直加共享盘/));
    const driveAdminSelect = screen
      .getAllByRole('combobox')
      .find((el) => el.textContent?.includes('共享盘管理员'));
    expect(driveAdminSelect).toBeDefined();
    await user.selectOptions(driveAdminSelect!, account.id);

    await user.click(screen.getByRole('button', { name: /签发.*SA/ }));

    const busyRegion = container.firstElementChild?.firstElementChild;
    const liveStatus = screen.getByRole('status');
    await waitFor(() => {
      expect(busyRegion).toHaveAttribute('aria-busy', 'true');
      expect(busyRegion?.contains(liveStatus)).toBe(false);
      expect(liveStatus).toHaveTextContent('正在执行 SA 签发与授权...');
    });

    await act(async () => {
      resolveRun?.(makeProvisionReport());
    });

    expect(await screen.findByText('已签发 2 个 SA 密钥并授权')).toBeInTheDocument();
    await waitFor(() => {
      expect(busyRegion).not.toHaveAttribute('aria-busy');
      expect(liveStatus).toHaveTextContent('执行回执已完成');
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '全自动 SA 签发/授权流程执行完成' })
      );
    });
    expect(liveStatus).toHaveClass('sr-only', '!mt-0');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('switches between generate and existing_pool source modes and surfaces partial-error/cancelled receipts', async () => {
    const user = userEvent.setup();
    const account = makeGcpAccount();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });
    const pool = makePool({ id: 'pool-1', name: 'Existing Pool', account_ids: ['sa-1'] });

    installFetchRouter({
      'GET /api/accounts': () => [account],
      'GET /api/pools': () => ({ pools: [pool], health: [], drive_roles: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/sa-provision/free-groups': () => [],
      'GET /api/pools/pool-1/sa-emails': () => ({
        emails: ['sf-sa-1@proj-alpha.iam.gserviceaccount.com'],
        count: 1,
      }),
      'POST /api/sa-provision/run': () =>
        makeProvisionReport({
          created_sa_count: 0,
          cancelled: true,
          steps: [{ stage: 'drive_perms', ok: false, message: '共享盘授权被手动中断' }],
          errors: ['403 Forbidden: drive permission denied'],
        }),
    });

    const { container } = render(
      <SaAutoProvisionTab
        accounts={[account]}
        pools={[pool]}
        drives={[drive]}
        onOpenAddOAuth={vi.fn()}
      />
    );

    const existingPoolBtn = screen.getByRole('button', { name: /使用已有号池 \(1\)/ });
    await user.click(existingPoolBtn);
    expect(existingPoolBtn).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('button', { name: /展开 10 个一批邮箱复制/ }));
    expect(await screen.findByRole('button', { name: '复制全部 (1)' })).toBeInTheDocument();

    await user.click(screen.getByLabelText(/管理员直加共享盘/));
    const driveAdminSelect = screen
      .getAllByRole('combobox')
      .find((el) => el.textContent?.includes('共享盘管理员'));
    expect(driveAdminSelect).toBeDefined();
    await user.selectOptions(driveAdminSelect!, account.id);

    await user.click(screen.getByRole('button', { name: /读取所选号池 SA/ }));

    expect(await screen.findByText('已手动停止')).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('403 Forbidden: drive permission denied');
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'info',
          text: '任务已结束，共 1 条告警或错误，请查看下方回执',
        })
      );
    });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('blocks submission on validation failure and unmounts cleanly while GCP project fetch is pending', async () => {
    const user = userEvent.setup();
    const account = makeGcpAccount();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });

    const calls = installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
      'GET /api/sa-provision/gcp-projects': () => new Promise(() => {}),
    });

    const { unmount } = render(
      <SaAutoProvisionTab
        accounts={[account]}
        pools={[]}
        drives={[drive]}
        onOpenAddOAuth={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /签发.*SA/ }));
    expect(calls.some((c) => c.url === '/api/sa-provision/run')).toBe(false);
    expect(getToasts().some((t) => t.type === 'error')).toBe(true);

    await user.click(screen.getByRole('button', { name: /读取 GCP 项目/ }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /读取 GCP 项目/ })).toBeDisabled();
    });

    const gcpFetchCall = fetchMock.mock.calls.find(([input]) =>
      String(input).startsWith('/api/sa-provision/gcp-projects')
    );
    const pendingAbortSignal = gcpFetchCall?.[1]?.signal;
    expect(pendingAbortSignal).toBeDefined();
    expect(pendingAbortSignal?.aborted).toBe(false);

    unmount();
    expect(pendingAbortSignal?.aborted).toBe(true);
  });
});
