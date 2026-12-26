import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  GoogleAccount,
} from '../../../types/accounts';
import { PoolListSection } from '../PoolListSection';
import type { AccountPoolsController } from '../useAccountPools';

function createMockController(
  overrides: Partial<AccountPoolsController> = {}
): AccountPoolsController {
  const accounts = overrides.accounts ?? [];
  const accountMap =
    overrides.accountMap ??
    new Map<string, GoogleAccount>(accounts.map((account) => [account.id, account]));

  return {
    accounts,
    pools: [],
    drives: [],
    onRefreshAll: vi.fn().mockResolvedValue(undefined),
    refreshing: false,
    handleRefreshAll: vi.fn().mockResolvedValue(undefined),
    notify: vi.fn(),
    healthMap: new Map<string, AccountHealthSnapshot>(),
    roleMap: new Map<string, AccountDriveRole>(),
    accountMap,
    editingPool: null,
    setEditingPool: vi.fn(),
    isEditingPoolDirty: false,
    poolFieldErrors: {},
    saving: false,
    testingPoolId: '',
    auditingPool: null,
    setAuditingPool: vi.fn(),
    probingRolesPoolId: '',
    resettingPoolId: '',
    selectedRoleDriveByPool: {},
    setSelectedRoleDriveByPool: vi.fn(),
    collapsedPools: {},
    togglePoolCollapsed: vi.fn(),
    allCollapsed: false,
    toggleAllPoolsCollapsed: vi.fn(),
    copyEmailsModal: null,
    setCopyEmailsModal: vi.fn(),
    loadingCopyPoolId: '',
    deletingPool: null,
    setDeletingPool: vi.fn(),
    deletePoolIncludeLocalSas: false,
    setDeletePoolIncludeLocalSas: vi.fn(),
    deletingPoolBusy: false,
    handleOpenCopyEmails: vi.fn().mockResolvedValue(undefined),
    handleConfirmDeletePool: vi.fn().mockResolvedValue(undefined),
    testReports: {},
    openNewPool: vi.fn(),
    handleSavePool: vi.fn().mockResolvedValue(undefined),
    handleTestPool: vi.fn().mockResolvedValue(undefined),
    handleResetPoolHealth: vi.fn().mockResolvedValue(undefined),
    handleProbePoolRoles: vi.fn().mockResolvedValue(undefined),
    toggleMember: vi.fn(),
    authModalState: null,
    setAuthModalState: vi.fn(),
    handleOpenAuthModal: vi.fn(),
    ...overrides,
  };
}

describe('PoolListSection', () => {
  it('renders empty state and triggers openNewPool on CTA click', async () => {
    const user = userEvent.setup();
    const ctrl = createMockController({ pools: [] });

    render(<PoolListSection ctrl={ctrl} />);

    expect(screen.getByText('暂未配置号池分组')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /创建第一个号池/ }));
    expect(ctrl.openNewPool).toHaveBeenCalledTimes(1);
  });

  it('renders pool header summary, bound drive badge, member rows, and collapse state', async () => {
    const user = userEvent.setup();
    const sa = makeAccount({
      id: 'sa-1',
      name: 'SA Worker 1',
      email: 'sa-1@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      qps_limit: 8,
    });
    const oauth = makeAccount({
      id: 'oa-1',
      name: 'OAuth Main',
      email: 'owner@example.com',
      auth_type: 'oauth',
      qps_limit: null,
    });
    const pool = makePool({
      id: 'pool-1',
      name: '主力号池',
      description: '用于大盘并发拉树',
      account_ids: ['sa-1', 'oa-1'],
      strategy: 'least_inflight',
      cooldown_base_secs: 30,
    });
    const drive = makeDrive({
      drive_id: 'drv-1',
      drive_name: 'Movies Drive',
      pool_id: 'pool-1',
      total_nodes: 120_000,
    });
    const healthMap = new Map<string, AccountHealthSnapshot>([
      [
        'sa-1',
        {
          account_id: 'sa-1',
          status: 'healthy',
          inflight: 3,
          total_requests: 150,
          total_errors: 0,
          avg_latency_ms: 85,
          consecutive_failures: 0,
          cooldown_remaining_secs: 0,
          denied_drives: [],
        },
      ],
      [
        'oa-1',
        {
          account_id: 'oa-1',
          status: 'cooling',
          inflight: 0,
          total_requests: 40,
          total_errors: 2,
          avg_latency_ms: 210,
          consecutive_failures: 1,
          cooldown_remaining_secs: 18,
          denied_drives: [],
        },
      ],
    ]);

    const ctrl = createMockController({
      accounts: [sa, oauth],
      pools: [pool],
      drives: [drive],
      healthMap,
    });

    render(<PoolListSection ctrl={ctrl} />);

    const collapseBtn = screen.getByRole('button', { name: '主力号池' });
    expect(collapseBtn).toHaveAttribute('aria-expanded', 'true');
    const controlledId = collapseBtn.getAttribute('aria-controls');
    expect(controlledId).toBeTruthy();
    expect(document.getElementById(controlledId!)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3 })).toBeInTheDocument();
    expect(screen.getByText('最小并发 + 健康度优先')).toBeInTheDocument();
    expect(screen.getByText(/可用 1\/2 · 冷却基准 30s/)).toBeInTheDocument();
    expect(screen.getByText(/已绑 1 盘/)).toBeInTheDocument();
    expect(screen.getByText('用于大盘并发拉树')).toBeInTheDocument();

    // Member table content
    expect(screen.getByText('SA Worker 1')).toBeInTheDocument();
    expect(screen.getByText('8 QPS')).toBeInTheDocument();
    expect(screen.getByText('OAuth Main')).toBeInTheDocument();
    expect(screen.getByText('全局 QPS')).toBeInTheDocument();
    expect(screen.getByText('冷却中 18s')).toBeInTheDocument();
    expect(screen.getByText('2 错')).toBeInTheDocument();

    await user.click(collapseBtn);
    expect(ctrl.togglePoolCollapsed).toHaveBeenCalledWith('pool-1');
  });

  it('shows collapsed indicator and hides description when pool is collapsed', () => {
    const pool = makePool({
      id: 'pool-1',
      name: '折叠池',
      description: '展开时才显示',
      account_ids: [],
    });
    const ctrl = createMockController({
      pools: [pool],
      collapsedPools: { 'pool-1': true },
    });

    render(<PoolListSection ctrl={ctrl} />);

    expect(screen.getByRole('button', { name: '折叠池' })).toHaveAttribute(
      'aria-expanded',
      'false'
    );
    expect(screen.getByText('已折叠')).toBeInTheDocument();
    expect(screen.queryByText('展开时才显示')).not.toBeInTheDocument();
  });

  it('handles drive role selector change and displays writability status variants', async () => {
    const user = userEvent.setup();
    const sa1 = makeAccount({ id: 'sa-1', read_only_lock: false });
    const sa2 = makeAccount({ id: 'sa-2', read_only_lock: true });
    const pool = makePool({ id: 'pool-1', account_ids: ['sa-1', 'sa-2'] });
    const d1 = makeDrive({ drive_id: 'd1', drive_name: 'Drive A', pool_id: 'pool-1' });
    const d2 = makeDrive({ drive_id: 'd2', drive_name: 'Drive B', pool_id: 'pool-1' });
    const roleMap = new Map<string, AccountDriveRole>([
      [
        'sa-1::d1',
        {
          account_id: 'sa-1',
          drive_id: 'd1',
          role: 'content_manager',
          can_read: true,
          can_upload: true,
          can_trash_move: true,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
      [
        'sa-2::d1',
        {
          account_id: 'sa-2',
          drive_id: 'd1',
          role: 'viewer',
          can_read: true,
          can_upload: false,
          can_trash_move: false,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
      [
        'sa-2::d2',
        {
          account_id: 'sa-2',
          drive_id: 'd2',
          role: 'content_manager',
          can_read: true,
          can_upload: true,
          can_trash_move: true,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
    ]);

    const ctrl = createMockController({
      accounts: [sa1, sa2],
      pools: [pool],
      drives: [d1, d2],
      roleMap,
    });

    const { rerender } = render(<PoolListSection ctrl={ctrl} />);

    expect(
      screen.getByText(/1 个可写账号就绪（支持拉树 \/ 拉元数据 \/ 云端去重与回传）/)
    ).toBeInTheDocument();

    const select = screen.getByRole('combobox');
    await user.selectOptions(select, 'd2');
    expect(ctrl.setSelectedRoleDriveByPool).toHaveBeenCalledTimes(1);
    const updater = vi.mocked(ctrl.setSelectedRoleDriveByPool).mock.calls[0][0];
    expect(typeof updater === 'function' ? updater({}) : updater).toEqual({ 'pool-1': 'd2' });

    // Re-render with d2 selected -> cloudWritableLocked state
    const lockedCtrl = createMockController({
      accounts: [sa1, sa2],
      pools: [pool],
      drives: [d1, d2],
      roleMap,
      selectedRoleDriveByPool: { 'pool-1': 'd2' },
    });
    rerender(<PoolListSection ctrl={lockedCtrl} />);
    expect(screen.getByText(/有 1 个云端内容管理员，但均开启了本地只读锁/)).toBeInTheDocument();
  });

  it('renders recent test report banner when testReports has an entry for the pool', () => {
    const sa = makeAccount({ id: 'sa-1', name: 'SA-1' });
    const pool = makePool({ id: 'pool-1', account_ids: ['sa-1'] });
    const ctrl = createMockController({
      accounts: [sa],
      pools: [pool],
      testReports: {
        'pool-1': {
          total: 2,
          ok_count: 1,
          results: [
            {
              account_id: 'sa-1',
              name: 'SA-1',
              email: 'sa-1@example.com',
              ok: true,
              latency_ms: 120,
              message: 'token ok',
            },
            {
              account_id: 'sa-2',
              name: 'SA-2',
              email: 'sa-2@example.com',
              ok: false,
              latency_ms: 450,
              message: 'invalid_grant',
            },
          ],
        },
      },
    });

    render(<PoolListSection ctrl={ctrl} />);

    expect(screen.getByText('最近测活结果：正常 1 / 2')).toBeInTheDocument();
    expect(screen.getByText('120ms')).toBeInTheDocument();
    expect(screen.getByText('450ms')).toBeInTheDocument();
    expect(screen.getByTitle('invalid_grant')).toBeInTheDocument();
  });

  it('wires all header action buttons and respects disabled conditions', async () => {
    const user = userEvent.setup();
    const sa = makeAccount({ id: 'sa-1' });
    const pool = makePool({ id: 'pool-1', name: 'Action Pool', account_ids: ['sa-1'] });
    const drive = makeDrive({ drive_id: 'd1', pool_id: 'pool-1' });
    const ctrl = createMockController({
      accounts: [sa],
      pools: [pool],
      drives: [drive],
    });

    render(<PoolListSection ctrl={ctrl} />);

    await user.click(screen.getByRole('button', { name: /检测网盘权限/ }));
    expect(ctrl.handleProbePoolRoles).toHaveBeenCalledWith(pool);

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '授权与清理' }));
    expect(ctrl.handleOpenAuthModal).toHaveBeenCalledWith(pool, 'grant');

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '复制 SA 邮箱' }));
    expect(ctrl.handleOpenCopyEmails).toHaveBeenCalledWith(pool);

    await user.click(screen.getByRole('button', { name: /批量测活/ }));
    expect(ctrl.handleTestPool).toHaveBeenCalledWith('pool-1');

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '清理无效号' }));
    expect(ctrl.setAuditingPool).toHaveBeenCalledWith(pool);

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '重置冷却' }));
    expect(ctrl.handleResetPoolHealth).toHaveBeenCalledWith(pool);

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '编辑号池' }));
    expect(ctrl.setEditingPool).toHaveBeenCalledWith({
      id: pool.id,
      name: pool.name,
      description: pool.description,
      account_ids: ['sa-1'],
      strategy: pool.strategy,
      cooldown_base_secs: pool.cooldown_base_secs,
    });

    await user.click(screen.getByRole('button', { name: '更多号池操作：Action Pool' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除号池' }));
    expect(ctrl.setDeletingPool).toHaveBeenCalledWith(pool);
    expect(ctrl.setDeletePoolIncludeLocalSas).toHaveBeenCalledWith(false);
  });

  it('keeps 清理无效号 enabled for dangling account_ids while disabling member-dependent actions', async () => {
    const user = userEvent.setup();
    const pool = makePool({ id: 'pool-dangling', account_ids: ['deleted-acc-id'] });
    const ctrl = createMockController({
      accounts: [],
      pools: [pool],
      drives: [makeDrive()],
    });

    render(<PoolListSection ctrl={ctrl} />);

    const table = screen.getByRole('table');
    expect(
      within(table).getByText('该号池尚未勾选成员账号，请点击「编辑」添加')
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /检测网盘权限/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /批量测活/ })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: `更多号池操作：${pool.name}` }));
    expect(await screen.findByRole('menuitem', { name: '授权与清理' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '复制 SA 邮箱' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '清理无效号' })).not.toHaveAttribute(
      'aria-disabled',
      'true'
    );
  });

  it('excludes restricted members on active drive from healthy count and renders restricted badge tooltip', () => {
    const sa1 = makeAccount({ id: 'sa-1', name: 'SA 1', auth_type: 'service_account' });
    const sa2 = makeAccount({ id: 'sa-2', name: 'SA 2', auth_type: 'service_account' });
    const sa3 = makeAccount({ id: 'sa-3', name: 'SA 3', auth_type: 'service_account' });
    const pool = makePool({
      id: 'pool-restricted',
      name: '主同步号池',
      account_ids: ['sa-1', 'sa-2', 'sa-3'],
      cooldown_base_secs: 15,
    });
    const drv1 = makeDrive({
      drive_id: 'drv-movies',
      drive_name: '电影主盘',
      pool_id: 'pool-restricted',
    });
    const drv2 = makeDrive({
      drive_id: 'drv-tv',
      drive_name: '剧集盘',
      pool_id: 'pool-restricted',
    });
    const healthMap = new Map<string, AccountHealthSnapshot>([
      [
        'sa-1',
        {
          account_id: 'sa-1',
          status: 'healthy',
          inflight: 1,
          total_requests: 100,
          total_errors: 0,
          avg_latency_ms: 40,
          consecutive_failures: 0,
          cooldown_remaining_secs: 0,
          denied_drives: [],
        },
      ],
      [
        'sa-2',
        {
          account_id: 'sa-2',
          status: 'restricted',
          inflight: 0,
          total_requests: 50,
          total_errors: 3,
          avg_latency_ms: 95,
          consecutive_failures: 1,
          cooldown_remaining_secs: 0,
          denied_drives: ['drv-movies'],
        },
      ],
      [
        'sa-3',
        {
          account_id: 'sa-3',
          status: 'restricted',
          inflight: 0,
          total_requests: 40,
          total_errors: 1,
          avg_latency_ms: 70,
          consecutive_failures: 0,
          cooldown_remaining_secs: 0,
          denied_drives: ['drv-tv'],
        },
      ],
    ]);

    const ctrl = createMockController({
      accounts: [sa1, sa2, sa3],
      pools: [pool],
      drives: [drv1, drv2],
      healthMap,
      selectedRoleDriveByPool: { 'pool-restricted': 'drv-movies' },
    });

    render(<PoolListSection ctrl={ctrl} />);

    // sa-1 is healthy and sa-3 is only denied on drv-tv, so 2/3 are available on drv-movies.
    expect(screen.getByText(/可用 2\/3 · 冷却基准 15s/)).toBeInTheDocument();

    const currentDriveRestricted = screen.getByText('当前盘受限');
    expect(currentDriveRestricted).toHaveAttribute(
      'title',
      '受限网盘：电影主盘（读取受限）· 点击重置健康可立即恢复'
    );

    const otherDriveRestricted = screen.getByText('部分受限');
    expect(otherDriveRestricted).toHaveAttribute(
      'title',
      '受限网盘：剧集盘（读取受限）· 点击重置健康可立即恢复'
    );
  });

  it('covers zero-node bound drive title, read-only concurrent pool summary, empty email fallback, and loading action spinners', async () => {
    const user = userEvent.setup();
    const viewerAcc = makeAccount({
      id: 'sa-viewer',
      name: 'Viewer SA',
      email: '',
      auth_type: 'service_account',
      read_only_lock: false,
    });
    const pool = makePool({
      id: 'pool-ro',
      name: '只读并发池',
      account_ids: ['sa-viewer'],
    });
    const zeroNodeDrive = makeDrive({
      drive_id: 'drv-zero',
      drive_name: '空盘',
      pool_id: 'pool-ro',
      total_nodes: 0,
    });
    const roleMap = new Map<string, AccountDriveRole>([
      [
        'sa-viewer::drv-zero',
        {
          account_id: 'sa-viewer',
          drive_id: 'drv-zero',
          role: 'viewer',
          can_read: true,
          can_upload: false,
          can_trash_move: false,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
    ]);

    const ctrl = createMockController({
      accounts: [viewerAcc],
      pools: [pool],
      drives: [zeroNodeDrive],
      roleMap,
      probingRolesPoolId: 'pool-ro',
      testingPoolId: 'pool-ro',
      loadingCopyPoolId: 'pool-ro',
      resettingPoolId: 'pool-ro',
    });

    const { rerender } = render(<PoolListSection ctrl={ctrl} />);

    // Zero-node bound drive uses the non-recommended title without node count
    expect(screen.getByTitle('已绑定 1 个网盘')).toBeInTheDocument();
    // Read-only concurrent pool summary branch
    expect(
      screen.getByText('只读并发池（可并发拉树与拉元数据；如需云端去重请另配「内容管理员」SA）')
    ).toBeInTheDocument();
    // Empty email falls back to '-' and missing health defaults to 0 metrics
    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('0 错')).toBeInTheDocument();
    // Loading flags disable probe/test buttons and show loading label in menu
    expect(screen.getByRole('button', { name: /检测网盘权限/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /批量测活/ })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '更多号池操作：只读并发池' }));
    expect(await screen.findByRole('menuitem', { name: '加载 SA 邮箱中...' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(screen.getByRole('menuitem', { name: '重置冷却中...' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );

    // Selected drive missing from drives falls back to '目标盘' in empty role hint
    rerender(
      <PoolListSection
        ctrl={createMockController({
          accounts: [viewerAcc],
          pools: [pool],
          drives: [zeroNodeDrive],
          roleMap: new Map(),
          selectedRoleDriveByPool: { 'pool-ro': 'drv-missing' },
        })}
      />
    );
    expect(
      screen.getByText('点击右上角「检测网盘权限」识别各成员在「目标盘」中的真实角色')
    ).toBeInTheDocument();
  });

  it('renders no_access, manager, contributor role tags, live test report banner, aria-busy flags, and passes axe-core', async () => {
    const saMgr = makeAccount({ id: 'sa-mgr', name: 'SA Manager', read_only_lock: false });
    const saContrib = makeAccount({ id: 'sa-contrib', name: 'SA Contrib', read_only_lock: false });
    const saDenied = makeAccount({ id: 'sa-denied', name: 'SA Denied', read_only_lock: false });
    const pool = makePool({
      id: 'pool-a11y',
      name: '全角色池',
      account_ids: ['sa-mgr', 'sa-contrib', 'sa-denied'],
    });
    const drive = makeDrive({ drive_id: 'drv-a11y', drive_name: '主盘', pool_id: 'pool-a11y' });
    const roleMap = new Map<string, AccountDriveRole>([
      [
        'sa-mgr::drv-a11y',
        {
          account_id: 'sa-mgr',
          drive_id: 'drv-a11y',
          role: 'manager',
          can_read: true,
          can_upload: true,
          can_trash_move: true,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
      [
        'sa-contrib::drv-a11y',
        {
          account_id: 'sa-contrib',
          drive_id: 'drv-a11y',
          role: 'contributor',
          can_read: true,
          can_upload: true,
          can_trash_move: false,
          error: '',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
      [
        'sa-denied::drv-a11y',
        {
          account_id: 'sa-denied',
          drive_id: 'drv-a11y',
          role: 'no_access',
          can_read: false,
          can_upload: false,
          can_trash_move: false,
          error: '403',
          checked_at: '2026-01-01T00:00:00Z',
        },
      ],
    ]);

    const ctrl = createMockController({
      accounts: [saMgr, saContrib, saDenied],
      pools: [pool],
      drives: [drive],
      roleMap,
      probingRolesPoolId: 'pool-a11y',
      testingPoolId: 'pool-a11y',
      testReports: {
        'pool-a11y': {
          total: 3,
          ok_count: 2,
          results: [
            {
              account_id: 'sa-mgr',
              name: 'SA Manager',
              email: 'mgr@example.com',
              ok: true,
              latency_ms: 90,
              message: 'ok',
            },
          ],
        },
      },
    });

    const { container, rerender } = render(<PoolListSection ctrl={ctrl} />);

    expect(screen.getByText('管理员 1')).toBeInTheDocument();
    expect(screen.getByText('贡献者 1')).toBeInTheDocument();
    expect(screen.getByText('无权限 1')).toBeInTheDocument();

    const statusBanner = screen.getByRole('status');
    expect(statusBanner).toHaveAttribute('aria-live', 'polite');
    expect(statusBanner).toHaveTextContent('最近测活结果：正常 2 / 3');

    expect(screen.getByRole('button', { name: /检测网盘权限/ })).toHaveAttribute(
      'aria-busy',
      'true'
    );
    expect(screen.getByRole('button', { name: /批量测活/ })).toHaveAttribute('aria-busy', 'true');

    expect(
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations
    ).toEqual([]);

    rerender(<PoolListSection ctrl={createMockController({ pools: [] })} />);
    expect(
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations
    ).toEqual([]);
  });
});
