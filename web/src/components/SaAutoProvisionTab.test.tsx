import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, makeAccount, makeDrive, makePool } from '../test/fixtures';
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
    const { container } = render(
      <SaAutoProvisionTab accounts={[]} pools={[]} drives={[]} onOpenAddOAuth={vi.fn()} />
    );

    expect(screen.getByText('通过官方 REST API 自动签发 SA 并归入号池')).toBeInTheDocument();
    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveAttribute('aria-live', 'polite');
    expect(liveStatus).toHaveAttribute('aria-atomic', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SaProvisionReceipt and announces summary via visually-hidden LiveStatus after provisioning', async () => {
    const user = userEvent.setup();
    const account = makeGcpAccount();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });

    const calls = installFetchRouter({
      'GET /api/accounts': () => [account],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/sa-provision/gcp-projects': () => [
        {
          project_id: 'proj-alpha',
          name: 'Alpha Project',
          project_number: '998877',
          existing_sa_count: 1,
        },
      ],
      'POST /api/sa-provision/run': () => ({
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
        steps: [{ ok: true, message: '已签发 2 个 SA 密钥并授权' }],
        errors: [],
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
    await waitFor(() => {
      expect(calls.some((c) => c.url.startsWith('/api/sa-provision/gcp-projects'))).toBe(true);
    });

    await user.click(screen.getByLabelText(/管理员直加共享盘/));
    const driveAdminSelect = screen
      .getAllByRole('combobox')
      .find((el) => el.textContent?.includes('共享盘管理员'));
    if (driveAdminSelect) {
      await user.selectOptions(driveAdminSelect, account.id);
    }

    await user.click(screen.getByRole('button', { name: /签发.*SA/ }));

    expect(await screen.findByText('已签发 2 个 SA 密钥并授权')).toBeInTheDocument();
    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveClass('sr-only');
    expect(liveStatus.textContent).not.toBe('');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
