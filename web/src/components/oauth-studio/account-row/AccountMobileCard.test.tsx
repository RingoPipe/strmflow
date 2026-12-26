import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import type { AccountHealthSnapshot } from '../../../types/accounts';
import { AccountMobileCard } from './AccountMobileCard';
import { needsHealthReset, type AccountTableRowProps } from './accountRowHelpers';

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 0,
    total_requests: 10,
    total_errors: 0,
    avg_latency_ms: 60,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

function renderCard(overrides: Partial<AccountTableRowProps> = {}) {
  const props: AccountTableRowProps = {
    account: makeAccount({
      id: 'oauth-1',
      name: 'Studio Admin',
      email: 'admin@example.com',
      qps_limit: 6,
      read_only_lock: false,
    }),
    health: makeHealth({ account_id: 'oauth-1' }),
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
    ...overrides,
  };

  return {
    ...render(<AccountMobileCard {...props} />),
    props,
  };
}

describe('AccountMobileCard', () => {
  it('renders OAuth card with account-specific copy label, 44px edit button, and menu actions', async () => {
    const user = userEvent.setup();
    const { container, props } = renderCard();

    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(screen.getByText('Studio Admin')).toBeInTheDocument();
    expect(screen.getByText('OAuth')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制 Studio Admin 邮箱' })).toBeInTheDocument();

    const editButton = screen.getByRole('button', { name: '编辑 Studio Admin' });
    expect(editButton.className).toContain('min-h-[44px]');
    await user.click(editButton);
    expect(props.onEdit).toHaveBeenCalledWith(props.account);

    await user.click(screen.getByRole('button', { name: '更多操作：Studio Admin' }));
    await user.click(await screen.findByRole('menuitem', { name: '挂载个人盘' }));
    expect(props.onAddPersonalDrive).toHaveBeenCalledWith('oauth-1');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders fallback dash when email is missing and supports personal drive removal', async () => {
    const user = userEvent.setup();
    const personalDrive = makeDrive({
      drive_id: 'root',
      account_id: 'oauth-no-email',
      drive_name: 'Personal',
      is_team_drive: false,
    });
    const { props } = renderCard({
      account: makeAccount({ id: 'oauth-no-email', name: 'No Email', email: '' }),
      personalDrive,
    });

    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /复制/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多操作：No Email' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除个人盘' }));
    expect(props.onRemovePersonalDrive).toHaveBeenCalledWith(personalDrive);
  });

  it('renders SA checkbox selection, project ID, health reset button, and direct cleanup action', async () => {
    const user = userEvent.setup();
    const saAccount = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      email: 'sf-sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      sa_project_id: 'proj-alpha',
    });

    const { props } = renderCard({
      account: saAccount,
      health: makeHealth({
        account_id: 'sa-1',
        status: 'healthy',
        denied_drives: ['td-1'],
      }),
      saChecked: true,
    });

    const card = screen.getByTestId('account-mobile-card-sa-1');
    expect(card.className).toContain('sf-row-selected');
    expect(screen.getByText('proj-alpha')).toBeInTheDocument();

    const checkbox = screen.getByRole('checkbox', { name: '选择 Service Account sf-sa-01' });
    expect(checkbox).toBeChecked();
    await user.click(checkbox);
    expect(props.onToggleSa).toHaveBeenCalledWith('sa-1', false);

    await user.click(screen.getByRole('button', { name: '重置冷却/异常状态' }));
    expect(props.onResetHealth).toHaveBeenCalledWith(saAccount);

    await user.click(screen.getByRole('button', { name: '更多操作：sf-sa-01' }));
    await user.click(await screen.findByRole('menuitem', { name: /清理流/ }));
    expect(props.onDirectCleanup).toHaveBeenCalledWith(saAccount);
  });
});

describe('needsHealthReset', () => {
  it('returns true for cooling, dead, restricted, or denied_drives snapshots and false otherwise', () => {
    expect(needsHealthReset(undefined)).toBe(false);
    expect(needsHealthReset(makeHealth({ status: 'healthy', denied_drives: [] }))).toBe(false);
    expect(needsHealthReset(makeHealth({ status: 'disabled', denied_drives: [] }))).toBe(false);
    expect(needsHealthReset(makeHealth({ status: 'cooling' }))).toBe(true);
    expect(needsHealthReset(makeHealth({ status: 'dead' }))).toBe(true);
    expect(needsHealthReset(makeHealth({ status: 'restricted' }))).toBe(true);
    expect(needsHealthReset(makeHealth({ status: 'healthy', denied_drives: ['td-9'] }))).toBe(true);
  });
});
