import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { OAuthStudioPanel } from './OAuthStudioPanel';
import { AccountPoolTab } from './AccountPoolTab';
import { SaAutoProvisionTab } from './SaAutoProvisionTab';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { openMock } from '../test/setup';
import { installFetchRouter, makeAccount, makeConfig, makeDrive, makePool } from '../test/fixtures';

describe('OAuthStudioPanel authorization & rclone import flows', () => {
  beforeAll(async () => {
    await import('./accounts/modals/AddAccountModal');
  }, 30_000);

  it('generates OAuth URL and exchanges callback code', async () => {
    const user = userEvent.setup();

    const calls = installFetchRouter({
      'GET /api/config': () => makeConfig(),
      'GET /api/accounts': () => [makeAccount()],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [makeDrive()],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/oauth/url': () => ({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=abc',
        state: 'abc',
      }),
      'POST /api/oauth/exchange': () =>
        makeAccount({ id: 'acc-new', name: 'New OAuth', email: 'new@example.com' }),
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      accounts: [makeAccount()],
      pools: [],
      accountHealth: [],
      accountDriveRoles: [],
      drives: [makeDrive()],
    });

    render(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );

    // Open Add Account modal (lazy-loaded)
    await user.click(screen.getByRole('button', { name: /添加 OAuth 账号/ }));

    // Generate OAuth URL -> opens Google auth page in new window
    fireEvent.change(
      await screen.findByPlaceholderText('xxx.apps.googleusercontent.com', {}, { timeout: 5000 }),
      {
        target: { value: 'client-id-flow' },
      }
    );
    fireEvent.change(screen.getByLabelText(/Client Secret/), {
      target: { value: 'client-secret-flow' },
    });
    await user.click(screen.getByRole('button', { name: /打开 Google 授权页/ }));
    await waitFor(() => {
      const urlCall = calls.find((c) => c.url === '/api/oauth/url');
      expect(urlCall?.method).toBe('POST');
      expect(urlCall?.body.custom_scopes).toContain(
        'https://www.googleapis.com/auth/drive.readonly'
      );
    });
    expect(openMock).toHaveBeenCalledWith(
      'https://accounts.google.com/o/oauth2/v2/auth?state=abc',
      '_blank',
      'noopener,noreferrer'
    );
    await waitFor(() => {
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(1);
    });

    // Exchange callback URL / code
    const codeInput = screen.getByPlaceholderText(/粘贴回调 URL/);
    fireEvent.change(codeInput, {
      target: { value: 'http://localhost:8686/api/oauth/callback?code=4/testcode' },
    });
    await user.click(screen.getByRole('button', { name: '换取 Token' }));

    await waitFor(() => {
      const exCall = calls.find((c) => c.url === '/api/oauth/exchange');
      expect(exCall?.body.code_or_url).toBe(
        'http://localhost:8686/api/oauth/callback?code=4/testcode'
      );
      expect(exCall?.body.state).toBe('abc');
    });
    await waitFor(() => {
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/accounts').length
      ).toBeGreaterThanOrEqual(1);
    });
  });

  it('imports accounts from rclone.conf', async () => {
    const user = userEvent.setup();

    const calls = installFetchRouter({
      'GET /api/accounts': () => [makeAccount()],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [makeDrive()],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/accounts/import-rclone': () => ({ accounts_added: 2, drives_added: 3 }),
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      accounts: [makeAccount()],
      pools: [],
      accountHealth: [],
      accountDriveRoles: [],
      drives: [makeDrive()],
    });

    render(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );

    // Open Add Account modal and switch to Rclone import tab
    await user.click(screen.getByRole('button', { name: /添加 OAuth 账号/ }));
    await user.click(
      await screen.findByRole('tab', { name: /导入 rclone\.conf/ }, { timeout: 5000 })
    );
    const confArea = screen.getByPlaceholderText(/\[gd\]/);
    fireEvent.change(confArea, {
      target: { value: '[gdrive]\ntype = drive\ntoken = {}' },
    });
    await user.click(screen.getByRole('button', { name: '解析并导入' }));

    await waitFor(() => {
      const rcCall = calls.find((c) => c.url === '/api/accounts/import-rclone');
      expect(rcCall?.body.rclone_conf).toContain('[gdrive]');
      expect(rcCall?.body.read_only_lock).toBe(true);
      expect(rcCall?.body.auto_add_team_drives).toBe(true);
    });
    await waitFor(() => {
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/accounts').length
      ).toBeGreaterThanOrEqual(1);
    });
  });

  it('lazy-loads secondary OAuth tabs and maintenance modals on demand', async () => {
    const user = userEvent.setup();
    const sa = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj-1.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-1',
    });
    const oauth = makeAccount({
      id: 'acc-1',
      name: 'Drive Admin',
      email: 'admin@example.com',
      auth_type: 'oauth',
    });

    installFetchRouter({
      'POST /api/accounts/audit': () => ({
        total: 2,
        ok_count: 2,
        dead_count: 0,
        no_drive_count: 0,
        transient_count: 0,
        dangling_account_ids: [],
        items: [],
      }),
      'GET /api/sa-provision/free-groups': () => [],
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      accounts: [oauth, sa],
      pools: [makePool({ id: 'pool-1', name: 'Lazy Pool', account_ids: ['sa-1'] })],
      accountHealth: [],
      accountDriveRoles: [],
      drives: [makeDrive()],
    });

    render(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );

    // Open lazy InvalidAccountAuditModal
    await user.click(screen.getByRole('button', { name: /检测无效账号/ }));
    expect(
      await screen.findByText(/全部账号 · 无效账号巡检与清理/, {}, { timeout: 5000 })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));

    // Switch to lazy AccountPoolTab
    await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
    expect(await screen.findByText('Lazy Pool', {}, { timeout: 5000 })).toBeInTheDocument();

    // Switch to lazy ServiceAccountImportTab
    await user.click(screen.getByRole('tab', { name: /批量导入 SA/ }));
    expect(
      await screen.findByText(/批量导入 Google Service Account \(SA\) JSON/, {}, { timeout: 5000 })
    ).toBeInTheDocument();
  });

  it('surfaces error toast when OAuth callback code exchange fails without crashing the modal', async () => {
    const user = userEvent.setup();

    const calls = installFetchRouter({
      'GET /api/config': () => makeConfig(),
      'GET /api/accounts': () => [makeAccount()],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [makeDrive()],
      'GET /api/overview': () => ({}),
      'POST /api/oauth/url': () => ({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=err-state',
        state: 'err-state',
      }),
      'POST /api/oauth/exchange': () => {
        throw new Error('invalid_grant: code expired');
      },
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      accounts: [makeAccount()],
      pools: [],
      accountHealth: [],
      accountDriveRoles: [],
      drives: [makeDrive()],
    });

    render(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /添加 OAuth 账号/ }));
    fireEvent.change(
      await screen.findByPlaceholderText('xxx.apps.googleusercontent.com', {}, { timeout: 5000 }),
      { target: { value: 'client-id-err' } }
    );
    fireEvent.change(screen.getByLabelText(/Client Secret/), {
      target: { value: 'client-secret-err' },
    });
    await user.click(screen.getByRole('button', { name: /打开 Google 授权页/ }));
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'POST' && c.url === '/api/oauth/url')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(1);
      expect(screen.getByRole('button', { name: '换取 Token' })).toBeEnabled();
    });

    const codeInput = screen.getByPlaceholderText(/粘贴回调 URL/);
    fireEvent.change(codeInput, {
      target: { value: 'http://localhost:8686/api/oauth/callback?code=expired' },
    });
    await user.click(screen.getByRole('button', { name: '换取 Token' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('invalid_grant'),
        })
      );
      expect(screen.getByRole('button', { name: '换取 Token' })).toBeEnabled();
    });
  });
});

describe('AccountPoolTab grant & six-stage dry-run cleanup flows', () => {
  beforeAll(async () => {
    await import('./accounts/modals/PoolAuthAndCleanupModal');
  }, 30_000);

  it('grants SA pool to drives and runs six-stage dry-run cleanup with stage payload verification', async () => {
    const user = userEvent.setup();

    const adminAcc = makeAccount({
      id: 'acc-admin',
      name: 'Drive Admin',
      email: 'admin@example.com',
      auth_type: 'oauth',
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
    });
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj-1.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-1',
    });
    const pool = makePool({ id: 'pool-1', name: 'Main SA Pool', account_ids: ['sa-1'] });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Team Media', is_team_drive: true });

    const calls = installFetchRouter({
      'GET /api/accounts': () => [adminAcc, sa1],
      'GET /api/pools': () => ({ pools: [pool], health: [], drive_roles: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/pools/pool-1/sa-emails': () => ({
        emails: ['sf-sa-01@proj-1.iam.gserviceaccount.com'],
        count: 1,
      }),
      'GET /api/sa-provision/free-groups': () => [],
      'POST /api/sa-provision/run': () => ({
        project_id: 'proj-1',
        pool_id: 'pool-1',
        auth_mode: 'direct_sa',
        created_sa_count: 0,
        created_sa_emails: [],
        target_sa_emails: ['sf-sa-01@proj-1.iam.gserviceaccount.com'],
        group_email: '',
        group_members_added: 0,
        group_members_skipped: 0,
        drive_perms_created: 1,
        drive_perms_updated: 0,
        drive_perms_skipped: 0,
        cancelled: false,
        duration_ms: 120,
        steps: [],
        errors: [],
      }),
      'POST /api/sa-provision/cleanup': (req) => ({
        dry_run: req.body.dry_run,
        cancelled: false,
        duration_ms: 85,
        total_matched: 1,
        total_executed: 0,
        drive_matched: 1,
        drive_revoked: 0,
        drive_items: [],
        is_free_google_group: false,
        free_group_manage_url: '',
        org_group_email: '',
        org_group_members_matched: 0,
        org_group_members_removed: 0,
        org_group_members: [],
        org_group_will_delete: false,
        org_group_deleted: false,
        gcp_sas_matched: 0,
        gcp_sas_deleted: 0,
        gcp_sas: [],
        local_sas_matched: 0,
        local_sas_deleted: 0,
        local_sas: [],
        pool_will_delete: false,
        pool_deleted: false,
        unbound_drives: [],
        steps: [{ stage: 'drive_perms', ok: true, message: '[预演] 将收回 1 条共享盘权限' }],
        errors: [],
      }),
    });

    render(
      <ConfirmProvider>
        <AccountPoolTab
          accounts={[adminAcc, sa1]}
          pools={[pool]}
          healthList={[]}
          driveRoles={[]}
          drives={[drive]}
        />
      </ConfirmProvider>
    );

    // Open Pool Auth & Cleanup modal (lazy-loaded)
    await user.click(screen.getByRole('button', { name: '更多号池操作：Main SA Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '授权与清理' }));

    // Switch to direct SA mode, select admin account, and run grant
    await user.click(
      await screen.findByRole('button', { name: /模式 3 · 管理员直加 SA/ }, { timeout: 5000 })
    );
    const selects = screen.getAllByRole('combobox');
    await user.selectOptions(selects[0], 'acc-admin');

    await user.click(screen.getByRole('button', { name: '执行授权' }));
    await waitFor(() => {
      const grantCall = calls.find((c) => c.url === '/api/sa-provision/run');
      expect(grantCall?.body).toMatchObject({
        generate_sas: false,
        pool_id: 'pool-1',
        auth_mode: 'direct_sa',
        drive_admin_account_id: 'acc-admin',
        drive_ids: ['drv-1'],
      });
    });

    // Switch to Cleanup tab and run 6-stage dry-run preview
    await user.click(screen.getByRole('tab', { name: /安全清理/ }));
    expect(screen.getByText('收回共享盘权限（直加 SA、域名群组与免费群组）')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /演练预览 \(Dry-Run\)/ }));
    await waitFor(() => {
      const cleanCall = calls.find((c) => c.url === '/api/sa-provision/cleanup');
      expect(cleanCall?.body).toMatchObject({
        pool_id: 'pool-1',
        dry_run: true,
        revoke_drive_permissions: true,
        drive_admin_account_id: 'acc-admin',
        drive_ids: ['drv-1'],
      });
    });
    expect(await screen.findByText(/\[预演\] 将收回 1 条共享盘权限/)).toBeInTheDocument();
  });
});

describe('SaAutoProvisionTab GCP provisioning flow', () => {
  it('loads GCP projects, checks drive admin quotas, and submits SA provisioning request', async () => {
    const user = userEvent.setup();

    const gcpAdmin = makeAccount({
      id: 'acc-gcp',
      name: 'GCP Owner',
      email: 'owner@example.com',
      auth_type: 'oauth',
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform',
    });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });

    const calls = installFetchRouter({
      'GET /api/accounts': () => [gcpAdmin],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/sa-provision/free-groups': () => [],
      'GET /api/sa-provision/gcp-projects': () => [
        {
          project_id: 'strmflow-proj-1',
          name: 'StrmFlow Proj',
          project_number: '123456',
          existing_sa_count: 2,
        },
      ],
      'POST /api/sa-provision/check-drives': () => [
        {
          drive_id: 'drv-1',
          drive_name: 'Movies TD',
          can_manage_members: true,
          domain_users_only: false,
          total_members: 15,
          group_members: 2,
          direct_sa_members: 3,
          remaining_slots: 585,
          already_present_count: 0,
          error: '',
        },
      ],
      'POST /api/sa-provision/run': () => ({
        project_id: 'strmflow-proj-1',
        pool_id: 'pool-new',
        auth_mode: 'direct_sa',
        created_sa_count: 5,
        created_sa_emails: ['sf-sa-1@strmflow-proj-1.iam.gserviceaccount.com'],
        target_sa_emails: ['sf-sa-1@strmflow-proj-1.iam.gserviceaccount.com'],
        group_email: '',
        group_members_added: 0,
        group_members_skipped: 0,
        drive_perms_created: 1,
        drive_perms_updated: 0,
        drive_perms_skipped: 0,
        cancelled: false,
        duration_ms: 250,
        steps: [],
        errors: [],
      }),
    });

    render(
      <SaAutoProvisionTab
        accounts={[gcpAdmin]}
        pools={[]}
        drives={[drive]}
        onOpenAddOAuth={vi.fn()}
      />
    );

    // Load GCP projects
    await user.click(screen.getByRole('button', { name: /读取 GCP 项目/ }));
    expect(await screen.findByRole('option', { name: /strmflow-proj-1/ })).toBeInTheDocument();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已读取 1 个活跃 GCP 项目' })
    );

    // Switch to direct SA mode, select drive admin account, then run drive check
    await user.click(screen.getByLabelText(/管理员直加共享盘/));
    const driveAdminSelect = screen
      .getAllByRole('combobox')
      .find((el) => el.textContent?.includes('共享盘管理员'));
    expect(driveAdminSelect).toBeDefined();
    await user.selectOptions(driveAdminSelect!, 'acc-gcp');
    await user.click(
      await screen.findByRole('button', { name: /预检共享盘成员水位/ }, { timeout: 5000 })
    );
    await waitFor(() => {
      const checkCall = calls.find((c) => c.url === '/api/sa-provision/check-drives');
      expect(checkCall?.body).toMatchObject({
        drive_admin_account_id: 'acc-gcp',
        drive_ids: ['drv-1'],
      });
    });

    // Run SA provisioning
    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveAttribute('aria-live', 'polite');
    expect(liveStatus).toHaveAttribute('aria-atomic', 'true');
    expect(liveStatus).toHaveTextContent('');

    const runBtn = screen.getByRole('button', { name: /签发.*SA/ });
    await user.click(runBtn);
    await waitFor(() => {
      const runCall = calls.find((c) => c.url === '/api/sa-provision/run');
      expect(runCall?.body).toMatchObject({
        generate_sas: true,
        gcp_account_id: 'acc-gcp',
        project_id: 'strmflow-proj-1',
        auth_mode: 'direct_sa',
        drive_admin_account_id: 'acc-gcp',
        drive_ids: ['drv-1'],
      });
    });
    await waitFor(() => {
      expect(
        calls.filter((c) => c.method === 'GET' && c.url === '/api/accounts').length
      ).toBeGreaterThanOrEqual(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '全自动 SA 签发/授权流程执行完成' })
    );
    expect(screen.getByRole('status')).toBe(liveStatus);
    expect(liveStatus).toHaveTextContent('执行回执已完成');
    expect(liveStatus).toHaveTextContent('新签发 SA 5 个');
    expect(liveStatus).toHaveTextContent('目标 SA 共 1 个');
    expect(document.activeElement).not.toBe(liveStatus);
  });

  it('recovers button state and shows error toast when SA provisioning request rejects', async () => {
    const user = userEvent.setup();

    const gcpAdmin = makeAccount({
      id: 'acc-gcp-fail',
      name: 'GCP Owner',
      email: 'owner@example.com',
      auth_type: 'oauth',
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform',
    });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', is_team_drive: true });

    installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
      'GET /api/sa-provision/gcp-projects': () => [
        {
          project_id: 'strmflow-proj-fail',
          name: 'Fail Proj',
          project_number: '654321',
          existing_sa_count: 0,
        },
      ],
      'POST /api/sa-provision/run': () => {
        throw new Error('IAM quota exceeded');
      },
    });

    render(
      <SaAutoProvisionTab
        accounts={[gcpAdmin]}
        pools={[]}
        drives={[drive]}
        onOpenAddOAuth={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /读取 GCP 项目/ }));
    expect(await screen.findByRole('option', { name: /strmflow-proj-fail/ })).toBeInTheDocument();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已读取 1 个活跃 GCP 项目' })
    );

    await user.click(screen.getByLabelText(/管理员直加共享盘/));
    const driveAdminSelect = screen
      .getAllByRole('combobox')
      .find((el) => el.textContent?.includes('共享盘管理员'));
    expect(driveAdminSelect).toBeDefined();
    await user.selectOptions(driveAdminSelect!, 'acc-gcp-fail');

    const runBtn = screen.getByRole('button', { name: /签发.*SA/ });
    await user.click(runBtn);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('IAM quota exceeded'),
        })
      );
      expect(screen.getByRole('button', { name: /签发.*SA/ })).toBeEnabled();
    });
  });
});
