import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { AccountDriveRole, AccountHealthSnapshot } from '../types/accounts';
import { getToasts } from '../stores/toastStore';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeDrive,
  makePool,
} from '../test/fixtures';
import { AccountPoolTab } from './AccountPoolTab';
import { ConfirmProvider } from './ui/ConfirmDialog';

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 2,
    total_requests: 120,
    total_errors: 0,
    avg_latency_ms: 45,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

function makeDriveRole(overrides: Partial<AccountDriveRole> = {}): AccountDriveRole {
  return {
    account_id: 'acc-1',
    drive_id: 'drv-1',
    role: 'content_manager',
    can_read: true,
    can_upload: true,
    can_trash_move: true,
    error: '',
    checked_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

describe('AccountPoolTab', () => {
  it('renders empty state when no pools exist and opens new pool modal from CTA', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/accounts': () => [makeAccount({ id: 'acc-1', name: 'Primary OAuth' })],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/overview': () => ({}),
    });

    render(
      <AccountPoolTab
        accounts={[makeAccount({ id: 'acc-1', name: 'Primary OAuth' })]}
        pools={[]}
        healthList={[]}
      />
    );

    expect(screen.getByText(/已创建/)).toBeInTheDocument();
    expect(screen.getByText('暂未配置号池分组')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /全部折叠/ })).not.toBeInTheDocument();

    // Refresh button triggers accounts domain refresh
    await user.click(screen.getByRole('button', { name: /刷新状态/ }));
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/pools')).toBe(true);
    });

    // Empty state CTA opens the creation modal
    await user.click(screen.getByRole('button', { name: /创建第一个号池/ }));
    expect(screen.getByText('新建 Google 号池')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保存号池' })).toBeDisabled();
  });

  it('renders pool cards, member health/role badges, drive role filtering, and collapse toggles', async () => {
    const user = userEvent.setup();

    const accOAuth = makeAccount({
      id: 'acc-1',
      name: 'Drive Admin',
      email: 'admin@example.com',
      auth_type: 'oauth',
      qps_limit: 8,
      read_only_lock: false,
    });
    const saCooling = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      qps_limit: null,
      read_only_lock: true,
    });
    const saDead = makeAccount({
      id: 'sa-2',
      name: 'sf-sa-02',
      email: 'sf-sa-02@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      read_only_lock: false,
    });
    const saDisabled = makeAccount({
      id: 'sa-3',
      name: 'sf-sa-03',
      email: 'sf-sa-03@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      enabled: false,
      read_only_lock: false,
    });

    const drive1 = makeDrive({
      drive_id: 'drv-1',
      drive_name: 'Movies TD',
      pool_id: 'pool-1',
      total_nodes: 85_000,
    });
    const drive2 = makeDrive({
      drive_id: 'drv-2',
      drive_name: 'Anime TD',
      pool_id: 'pool-1',
      total_nodes: 12_000,
    });

    const pool1 = makePool({
      id: 'pool-1',
      name: '主力并发池',
      description: '电影与动漫共享盘并发拉树',
      account_ids: ['acc-1', 'sa-1', 'sa-2', 'sa-3'],
      strategy: 'least_inflight',
      cooldown_base_secs: 30,
    });
    const pool2 = makePool({
      id: 'pool-2',
      name: '空成员备用池',
      description: '',
      account_ids: [],
      strategy: 'failover',
      cooldown_base_secs: 60,
    });

    const healthList: AccountHealthSnapshot[] = [
      makeHealth({ account_id: 'acc-1', status: 'healthy', inflight: 3, total_requests: 500 }),
      makeHealth({
        account_id: 'sa-1',
        status: 'cooling',
        cooldown_remaining_secs: 25,
        total_errors: 4,
        avg_latency_ms: 180,
      }),
      makeHealth({
        account_id: 'sa-2',
        status: 'dead',
        dead_reason: 'invalid_grant: token revoked',
      }),
      makeHealth({ account_id: 'sa-3', status: 'disabled' }),
    ];

    const driveRoles: AccountDriveRole[] = [
      makeDriveRole({ account_id: 'acc-1', drive_id: 'drv-1', role: 'manager' }),
      makeDriveRole({
        account_id: 'sa-1',
        drive_id: 'drv-1',
        role: 'content_manager',
        can_trash_move: true,
      }),
      makeDriveRole({
        account_id: 'sa-2',
        drive_id: 'drv-1',
        role: 'viewer',
        can_upload: false,
        can_trash_move: false,
      }),
      makeDriveRole({
        account_id: 'sa-3',
        drive_id: 'drv-1',
        role: 'no_access',
        can_read: false,
        can_upload: false,
        can_trash_move: false,
      }),
      // Different roles for drv-2 to verify drive selector filtering
      makeDriveRole({
        account_id: 'acc-1',
        drive_id: 'drv-2',
        role: 'contributor',
        can_trash_move: false,
      }),
    ];

    render(
      <AccountPoolTab
        accounts={[accOAuth, saCooling, saDead, saDisabled]}
        pools={[pool1, pool2]}
        healthList={healthList}
        driveRoles={driveRoles}
        drives={[drive1, drive2]}
      />
    );

    // Pool headers, strategy badges, healthy ratio, bound drives summary
    expect(screen.getByText('主力并发池')).toBeInTheDocument();
    expect(screen.getByText('最小并发 + 健康度优先')).toBeInTheDocument();
    expect(screen.getByText('可用 1/4 · 冷却基准 30s')).toBeInTheDocument();
    expect(screen.getByText(/已绑 2 盘/)).toBeInTheDocument();
    expect(screen.getByText('空成员备用池')).toBeInTheDocument();
    expect(screen.getByText('主备故障转移')).toBeInTheDocument();
    expect(screen.getByText('该号池尚未勾选成员账号，请点击「编辑」添加')).toBeInTheDocument();

    // Health badges for all four states
    expect(screen.getByText('健康')).toBeInTheDocument();
    expect(screen.getByText('冷却中 25s')).toBeInTheDocument();
    const deadBadge = screen.getByText('授权失效');
    expect(deadBadge).toHaveAttribute('title', 'invalid_grant: token revoked');
    expect(screen.getByText('已禁用')).toBeInTheDocument();

    // Drive role badges & read-only lock indicators for drv-1
    expect(screen.getByText('管理员')).toBeInTheDocument();
    expect(screen.getByText('可写入')).toBeInTheDocument();
    expect(screen.getByText('内容管理员')).toBeInTheDocument();
    expect(screen.getByText('本地只读锁')).toBeInTheDocument();
    expect(screen.getByText('查看者')).toBeInTheDocument();
    expect(screen.getByText('无权限')).toBeInTheDocument();
    expect(
      screen.getByText('1 个可写账号就绪（支持拉树 / 拉元数据 / 云端去重与回传）')
    ).toBeInTheDocument();

    // Switch role filter select to drv-2 -> role badges and counts update accordingly
    const roleSelect = screen.getByRole('combobox');
    await user.selectOptions(roleSelect, 'drv-2');
    expect(screen.getByText('贡献者')).toBeInTheDocument();
    expect(screen.getByText('贡献者 1')).toBeInTheDocument();
    expect(screen.getByText('未检测 3')).toBeInTheDocument();

    // Collapse all pools, verify persistence, then expand all
    const collapseAllBtn = screen.getByRole('button', { name: /全部折叠/ });
    expect(collapseAllBtn).toHaveAttribute('aria-expanded', 'true');
    await user.click(collapseAllBtn);
    const expandAllBtn = screen.getByRole('button', { name: /全部展开/ });
    expect(expandAllBtn).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getAllByText('已折叠')).toHaveLength(2);
    expect(localStorage.getItem('strmflow_collapsed_pools')).toContain('"pool-1":true');

    await user.click(expandAllBtn);
    expect(screen.getByRole('button', { name: /全部折叠/ })).toHaveAttribute(
      'aria-expanded',
      'true'
    );
    expect(screen.queryByText('已折叠')).not.toBeInTheDocument();
  });

  it('creates, edits, and deletes pools via modals with expected API payloads', async () => {
    const user = userEvent.setup();

    const acc1 = makeAccount({ id: 'acc-1', name: 'OAuth 1', email: 'o1@example.com' });
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'SA 1',
      email: 'sa1@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
    });
    const existingPool = makePool({
      id: 'pool-1',
      name: '旧号池',
      description: '旧备注',
      account_ids: ['sa-1'],
      strategy: 'least_inflight',
      cooldown_base_secs: 20,
    });

    const calls = installFetchRouter({
      'GET /api/accounts': () => [acc1, sa1],
      'GET /api/pools': () => ({ pools: [existingPool], health: [], drive_roles: [] }),
      'GET /api/drives': () => [],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/pools': (req) => ({ id: 'pool-new', ...req.body }),
      'PUT /api/pools/pool-1': (req) => req.body,
      'DELETE /api/pools/pool-1': () => ({ ok: true, deleted_sa_count: 1 }),
    });

    render(<AccountPoolTab accounts={[acc1, sa1]} pools={[existingPool]} healthList={[]} />);

    // Create new pool
    await user.click(screen.getByRole('button', { name: /新建号池/ }));
    const createDialog = screen.getByRole('dialog');
    const nameInput = within(createDialog).getByPlaceholderText('例如：动漫只读并发池');
    const descInput = within(createDialog).getByPlaceholderText('选填，说明适用共享盘或项目来源');
    const strategySelect = within(createDialog).getByRole('combobox');

    await user.type(nameInput, '动漫只读池');
    await user.type(descInput, '动漫番剧专用');
    await user.selectOptions(strategySelect, 'round_robin');

    // Uncheck OAuth 1 so only SA 1 remains selected
    const checkboxes = within(createDialog).getAllByRole('checkbox');
    expect(checkboxes).toHaveLength(2);
    await user.click(checkboxes[0]);

    await user.click(within(createDialog).getByRole('button', { name: '保存号池' }));
    await waitFor(() => {
      const postCall = calls.find((c) => c.method === 'POST' && c.url === '/api/pools');
      expect(postCall?.body).toMatchObject({
        name: '动漫只读池',
        description: '动漫番剧专用',
        strategy: 'round_robin',
        account_ids: ['sa-1'],
        cooldown_base_secs: 15,
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '号池「动漫只读池」已保存' })
    );
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/pools')).toBe(true);
    });

    // Edit existing pool
    await user.click(screen.getByRole('button', { name: '更多号池操作：旧号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '编辑号池' }));
    const editDialog = screen.getByRole('dialog');
    expect(within(editDialog).getByText('编辑号池 - 旧号池')).toBeInTheDocument();
    const editNameInput = within(editDialog).getByDisplayValue('旧号池');
    await user.clear(editNameInput);
    await user.type(editNameInput, '主力号池 v2');
    await user.click(within(editDialog).getByRole('button', { name: '保存号池' }));

    await waitFor(() => {
      const putCall = calls.find((c) => c.method === 'PUT' && c.url === '/api/pools/pool-1');
      expect(putCall?.body).toMatchObject({
        id: 'pool-1',
        name: '主力号池 v2',
        account_ids: ['sa-1'],
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '号池「主力号池 v2」已保存' })
    );

    // Delete pool with local SA deletion option enabled
    await user.click(screen.getByRole('button', { name: '更多号池操作：旧号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除号池' }));
    const deleteDialog = screen.getByRole('dialog');
    expect(within(deleteDialog).getByText('删除号池 · 旧号池')).toBeInTheDocument();
    await user.click(within(deleteDialog).getByLabelText(/删除号池 \+ 同步删除池内本地 SA 记录/));
    await user.click(within(deleteDialog).getByRole('button', { name: /确认删除号池/ }));

    await waitFor(() => {
      const delCall = calls.find(
        (c) => c.method === 'DELETE' && c.url === '/api/pools/pool-1?delete_sa_members=true'
      );
      expect(delCall).toBeDefined();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已删除号池「旧号池」，已同步删除 1 个本地 SA 记录',
      })
    );
  });

  it('runs batch health test, role probe, cooldown reset, and SA email copy actions', async () => {
    const user = userEvent.setup();

    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
    });
    const pool = makePool({ id: 'pool-1', name: '测活号池', account_ids: ['sa-1'] });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', pool_id: 'pool-1' });

    const calls = installFetchRouter({
      'GET /api/accounts': () => [sa1],
      'GET /api/pools': () => ({ pools: [pool], health: [], drive_roles: [] }),
      'GET /api/overview': () => ({}),
      'POST /api/pools/pool-1/test': () => ({
        pool_id: 'pool-1',
        total: 1,
        ok_count: 1,
        results: [
          {
            account_id: 'sa-1',
            name: 'sf-sa-01',
            email: 'sf-sa-01@proj.iam.gserviceaccount.com',
            ok: true,
            latency_ms: 88,
            message: 'ok',
          },
        ],
      }),
      'POST /api/pools/pool-1/probe-roles': () => ({
        pool_id: 'pool-1',
        drives_probed: 1,
        roles: [],
        summary_by_drive: [
          {
            drive_id: 'drv-1',
            drive_name: 'Movies TD',
            manager: 0,
            content_manager: 1,
            contributor: 0,
            commenter: 0,
            viewer: 0,
            no_access: 0,
            error: 0,
          },
        ],
      }),
      'POST /api/pools/pool-1/reset-health': () => ({ ok: true, reset_count: 1 }),
      'GET /api/pools/pool-1/sa-emails': () => ({
        pool_id: 'pool-1',
        pool_name: '测活号池',
        count: 1,
        emails: ['sf-sa-01@proj.iam.gserviceaccount.com'],
        chunks: [['sf-sa-01@proj.iam.gserviceaccount.com']],
      }),
    });

    render(<AccountPoolTab accounts={[sa1]} pools={[pool]} healthList={[]} drives={[drive]} />);

    // Batch health test renders inline report and notifies success
    await user.click(screen.getByRole('button', { name: /批量测活/ }));
    expect(await screen.findByText('最近测活结果：正常 1 / 1')).toBeInTheDocument();
    expect(screen.getByText('88ms')).toBeInTheDocument();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '测活完成：1 / 1 个账号令牌签发正常' })
    );

    // Probe roles
    await user.click(screen.getByRole('button', { name: /检测网盘权限/ }));
    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'POST' && c.url === '/api/pools/pool-1/probe-roles')
      ).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '权限检测完成（1 盘）：Movies TD：管理员 0 · 内容管理员 1 · 查看者 0',
      })
    );

    // Reset health
    await user.click(screen.getByRole('button', { name: '更多号池操作：测活号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '重置冷却' }));
    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'POST' && c.url === '/api/pools/pool-1/reset-health')
      ).toBe(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已重置「测活号池」内全部账号的冷却与异常状态',
      })
    );

    // Copy SA emails opens modal
    await user.click(screen.getByRole('button', { name: '更多号池操作：测活号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '复制 SA 邮箱' }));
    expect(await screen.findByText('复制 SA 邮箱（每批 10 个） - 测活号池')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));
  });

  it('surfaces API error feedback via notify when save, test, reset, probe, or delete fail', async () => {
    const user = userEvent.setup();

    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
    });
    const pool = makePool({ id: 'pool-1', name: '故障池', account_ids: ['sa-1'] });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', pool_id: 'pool-1' });

    installFetchRouter({
      'POST /api/pools': () => jsonResponse({ error: '号池名称已存在' }, 400),
      'POST /api/pools/pool-1/test': () => jsonResponse({ error: '上游 Token 服务不可用' }, 502),
      'POST /api/pools/pool-1/reset-health': () => jsonResponse({ error: '重置冷却失败' }, 500),
      'POST /api/pools/pool-1/probe-roles': () => jsonResponse({ error: '权限探测超时' }, 504),
      'DELETE /api/pools/pool-1': () => jsonResponse({ error: '数据库写入锁定' }, 500),
    });

    render(<AccountPoolTab accounts={[sa1]} pools={[pool]} healthList={[]} drives={[drive]} />);

    // Failed save
    await user.click(screen.getByRole('button', { name: /新建号池/ }));
    await user.type(screen.getByPlaceholderText('例如：动漫只读并发池'), '重复名称');
    await user.click(screen.getByRole('button', { name: '保存号池' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '号池名称已存在' })
      );
    });
    await user.click(screen.getByRole('button', { name: '取消' }));

    // Failed batch test
    await user.click(screen.getByRole('button', { name: /批量测活/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '上游 Token 服务不可用' })
      );
    });

    // Failed reset health
    await user.click(screen.getByRole('button', { name: '更多号池操作：故障池' }));
    await user.click(await screen.findByRole('menuitem', { name: '重置冷却' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '重置冷却失败' })
      );
    });

    // Failed probe roles
    await user.click(screen.getByRole('button', { name: /检测网盘权限/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '权限探测超时' })
      );
    });

    // Failed delete
    await user.click(screen.getByRole('button', { name: '更多号池操作：故障池' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除号池' }));
    await user.click(screen.getByRole('button', { name: /确认删除号池/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '数据库写入锁定' })
      );
    });
    await user.click(screen.getByRole('button', { name: '取消' }));
  });

  it('opens and closes lazy PoolAuthAndCleanupModal and InvalidAccountAuditModal from menu and delete modal', async () => {
    const user = userEvent.setup();
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
    });
    const oauth1 = makeAccount({
      id: 'oa-1',
      name: 'Owner OAuth',
      email: 'owner@example.com',
      auth_type: 'oauth',
    });
    const pool = makePool({ id: 'pool-1', name: '运维号池', account_ids: ['sa-1'] });
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', pool_id: 'pool-1' });

    installFetchRouter({
      'GET /api/accounts': () => [sa1, oauth1],
      'GET /api/pools': () => ({ pools: [pool], health: [], drive_roles: [] }),
      'GET /api/overview': () => ({}),
      'GET /api/pools/pool-1/invalid-audit': () => ({
        pool_id: 'pool-1',
        total_accounts: 1,
        healthy_count: 1,
        dead_count: 0,
        dangling_ids: [],
        items: [],
      }),
      'POST /api/accounts/audit-invalid': () => ({
        pool_id: 'pool-1',
        total_accounts: 1,
        healthy_count: 1,
        dead_count: 0,
        dangling_ids: [],
        items: [],
      }),
    });

    render(
      <ConfirmProvider>
        <AccountPoolTab accounts={[sa1, oauth1]} pools={[pool]} healthList={[]} drives={[drive]} />
      </ConfirmProvider>
    );

    // Open PoolAuthAndCleanupModal via row menu
    await user.click(screen.getByRole('button', { name: '更多号池操作：运维号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '授权与清理' }));
    expect(
      await screen.findByText('号池授权与清理 · 运维号池', {}, { timeout: 5000 })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(screen.queryByText('号池授权与清理 · 运维号池')).not.toBeInTheDocument();
    });

    // Open PoolAuthAndCleanupModal in cleanup tab from PoolDeleteModal
    await user.click(screen.getByRole('button', { name: '更多号池操作：运维号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除号池' }));
    await user.click(screen.getByRole('button', { name: /打开云端与本地清理/ }));
    expect(
      await screen.findByText('号池授权与清理 · 运维号池', {}, { timeout: 5000 })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(screen.queryByText('号池授权与清理 · 运维号池')).not.toBeInTheDocument();
    });

    // Open InvalidAccountAuditModal via row menu and close it
    await user.click(screen.getByRole('button', { name: '更多号池操作：运维号池' }));
    await user.click(await screen.findByRole('menuitem', { name: '清理无效号' }));
    expect(
      await screen.findByText('无效账号巡检与清理 · 号池「运维号池」', {}, { timeout: 5000 })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(screen.queryByText('无效账号巡检与清理 · 号池「运维号池」')).not.toBeInTheDocument();
    });
  });

  it('passes axe accessibility checks in populated state', async () => {
    const account = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const pool = makePool({ id: 'pool-a11y', name: '无障碍号池', account_ids: ['acc-1'] });
    const { container } = render(
      <ConfirmProvider>
        <main>
          <h1>账号授权</h1>
          <AccountPoolTab
            accounts={[account]}
            pools={[pool]}
            healthList={[makeHealth({ account_id: 'acc-1' })]}
            driveRoles={[makeDriveRole({ account_id: 'acc-1', drive_id: 'drv-1' })]}
            drives={[makeDrive({ drive_id: 'drv-1', pool_id: 'pool-a11y' })]}
          />
        </main>
      </ConfirmProvider>
    );

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports keyboard disclosure, aria-controls linkage, modal focus restoration, and refresh failure feedback', async () => {
    const user = userEvent.setup();
    const account = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const pool = makePool({ id: 'pool-kbd', name: '键盘测试池', account_ids: ['acc-1'] });

    installFetchRouter({
      'GET /api/accounts': () => jsonResponse({ error: '后端刷新失败' }, 500),
      'GET /api/pools': () => jsonResponse({ error: '后端刷新失败' }, 500),
      'GET /api/drives': () => [],
      'GET /api/overview': () => ({}),
    });

    render(
      <ConfirmProvider>
        <AccountPoolTab
          accounts={[account]}
          pools={[pool]}
          healthList={[makeHealth({ account_id: 'acc-1' })]}
        />
      </ConfirmProvider>
    );

    // Toolbar collapse-all button references the pool list container via aria-controls
    const collapseAllBtn = screen.getByRole('button', { name: /全部折叠/ });
    const listId = collapseAllBtn.getAttribute('aria-controls');
    expect(listId).toBeTruthy();
    expect(document.getElementById(listId!)).toBeInTheDocument();

    // Keyboard Enter toggles individual pool disclosure and updates aria-expanded
    const poolToggleBtn = screen.getByRole('button', { name: '键盘测试池' });
    const bodyId = poolToggleBtn.getAttribute('aria-controls');
    expect(bodyId).toBeTruthy();
    expect(document.getElementById(bodyId!)).toBeInTheDocument();
    poolToggleBtn.focus();
    await user.keyboard('{Enter}');
    expect(poolToggleBtn).toHaveAttribute('aria-expanded', 'false');
    await user.keyboard(' ');
    expect(poolToggleBtn).toHaveAttribute('aria-expanded', 'true');

    // Opening and closing New Pool modal via Escape restores focus to the trigger button
    const createBtn = screen.getByRole('button', { name: /新建号池/ });
    await user.click(createBtn);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(createBtn).toHaveFocus();

    // Refresh error surfaces toast feedback without unhandled rejection
    await user.click(screen.getByRole('button', { name: /刷新状态/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('后端刷新失败'),
        })
      );
    });
  });
});
