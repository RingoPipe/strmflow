import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../test/fixtures';
import type { AccountHealthSnapshot } from '../../types/accounts';
import { AccountTableRow } from './AccountTableRow';

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 0,
    total_requests: 12,
    total_errors: 0,
    avg_latency_ms: 80,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

function renderRow(props: Partial<Parameters<typeof AccountTableRow>[0]> = {}) {
  const defaultProps: Parameters<typeof AccountTableRow>[0] = {
    account: makeAccount(),
    health: makeHealth(),
    personalDrive: undefined,
    saChecked: false,
    isScanning: false,
    onToggleSa: vi.fn(),
    onResetHealth: vi.fn().mockResolvedValue(undefined),
    onScanDrives: vi.fn().mockResolvedValue(undefined),
    onRemovePersonalDrive: vi.fn().mockResolvedValue(undefined),
    onAddPersonalDrive: vi.fn().mockResolvedValue(undefined),
    onEdit: vi.fn(),
    onDirectCleanup: vi.fn(),
    onDelete: vi.fn().mockResolvedValue(undefined),
    ...props,
  };
  return {
    ...render(
      <table>
        <tbody>
          <AccountTableRow {...defaultProps} />
        </tbody>
      </table>
    ),
    props: defaultProps,
  };
}

describe('AccountTableRow', () => {
  it('renders OAuth account details, scope tags, QPS, and invokes row callbacks', async () => {
    const user = userEvent.setup();
    const oauthAccount = makeAccount({
      id: 'oauth-1',
      name: 'Studio Admin',
      email: 'admin@example.com',
      auth_type: 'oauth',
      oauth_scopes:
        'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
      qps_limit: 8,
      read_only_lock: false,
    });

    const { props } = renderRow({ account: oauthAccount });

    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(screen.getByText('Studio Admin')).toBeInTheDocument();
    expect(screen.getByText('OAuth')).toBeInTheDocument();
    expect(screen.getByText('admin@example.com')).toBeInTheDocument();
    expect(screen.getByText('读写')).toBeInTheDocument();
    expect(screen.getByText('GCP建号')).toBeInTheDocument();
    expect(screen.getByText('组织群组')).toBeInTheDocument();
    expect(screen.getByText('8 QPS')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /清理流/ })).not.toBeInTheDocument();
    expect(screen.queryByTitle('重置冷却/异常状态')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多操作：Studio Admin' }));
    await user.click(await screen.findByRole('menuitem', { name: '扫描共享盘' }));
    expect(props.onScanDrives).toHaveBeenCalledWith('oauth-1');

    await user.click(screen.getByRole('button', { name: '更多操作：Studio Admin' }));
    await user.click(await screen.findByRole('menuitem', { name: '挂载个人盘' }));
    expect(props.onAddPersonalDrive).toHaveBeenCalledWith('oauth-1');

    await user.click(screen.getByRole('button', { name: '编辑 Studio Admin' }));
    expect(props.onEdit).toHaveBeenCalledWith(oauthAccount);

    await user.click(screen.getByRole('button', { name: '更多操作：Studio Admin' }));
    await user.click(await screen.findByRole('menuitem', { name: '删除本地账号' }));
    expect(props.onDelete).toHaveBeenCalledWith(oauthAccount);
  });

  it('renders personal drive remove button and disabled scanning state', async () => {
    const user = userEvent.setup();
    const personalDrive = makeDrive({
      drive_id: 'root',
      account_id: 'oauth-2',
      drive_name: 'My Drive',
      is_team_drive: false,
    });
    const oauthAccount = makeAccount({
      id: 'oauth-2',
      name: 'ReadOnly OAuth',
      email: '',
      read_only_lock: true,
      qps_limit: null,
    });

    const { props } = renderRow({
      account: oauthAccount,
      personalDrive,
      isScanning: true,
    });

    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('只读')).toBeInTheDocument();
    expect(screen.getByText('全局 QPS')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更多操作：ReadOnly OAuth' }));
    expect(await screen.findByRole('menuitem', { name: '扫描共享盘中...' })).toHaveAttribute(
      'aria-disabled',
      'true'
    );

    await user.click(screen.getByRole('menuitem', { name: '移除个人盘' }));
    expect(props.onRemovePersonalDrive).toHaveBeenCalledWith(personalDrive);
  });

  it('renders SA row controls, project ID, and cooling/dead health reset button', async () => {
    const user = userEvent.setup();
    const saAccount = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj-1.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-1',
      oauth_scopes: 'https://www.googleapis.com/auth/cloud-platform',
    });

    const { props } = renderRow({
      account: saAccount,
      health: makeHealth({ account_id: 'sa-1', status: 'cooling', cooldown_remaining_secs: 45 }),
      saChecked: true,
    });

    const checkbox = screen.getByRole('checkbox');
    expect(checkbox).toBeChecked();
    expect(screen.getByText('SA')).toBeInTheDocument();
    expect(screen.getByText('proj-1')).toBeInTheDocument();
    expect(screen.queryByText('GCP建号')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '+ 个人盘' })).not.toBeInTheDocument();

    await user.click(checkbox);
    expect(props.onToggleSa).toHaveBeenCalledWith('sa-1', false);

    await user.click(screen.getByTitle('重置冷却/异常状态'));
    expect(props.onResetHealth).toHaveBeenCalledWith(saAccount);

    await user.click(screen.getByRole('button', { name: '更多操作：sf-sa-01' }));
    await user.click(await screen.findByRole('menuitem', { name: /清理流/ }));
    expect(props.onDirectCleanup).toHaveBeenCalledWith(saAccount);
  });

  it('renders restricted status badge with drive tooltip and exposes reset button', async () => {
    const user = userEvent.setup();
    const saAccount = makeAccount({
      id: 'sa-restricted',
      name: 'sa-worker-03',
      auth_type: 'service_account',
    });

    const { props } = renderRow({
      account: saAccount,
      health: makeHealth({
        account_id: 'sa-restricted',
        status: 'restricted',
        denied_drives: ['drv-movies'],
      }),
      driveNamesById: new Map([['drv-movies', '电影主盘']]),
    });

    const badge = screen.getByText('部分受限');
    expect(badge).toHaveAttribute(
      'title',
      '受限网盘：电影主盘（读取受限）· 点击重置健康可立即恢复'
    );

    await user.click(screen.getByTitle('重置冷却/异常状态'));
    expect(props.onResetHealth).toHaveBeenCalledWith(saAccount);
  });

  it('enforces accessible touch target sizing on health reset button and passes axe audit', async () => {
    const saAccount = makeAccount({
      id: 'sa-a11y',
      name: 'sa-a11y-01',
      auth_type: 'service_account',
      sa_project_id: 'proj-a11y',
    });

    const { container } = renderRow({
      account: saAccount,
      health: makeHealth({ account_id: 'sa-a11y', status: 'cooling', cooldown_remaining_secs: 20 }),
    });

    const resetBtn = screen.getByRole('button', { name: '重置冷却/异常状态' });
    expect(resetBtn.className).toContain('min-h-[44px]');
    expect(resetBtn.className).toContain('min-w-[44px]');
    expect(resetBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
