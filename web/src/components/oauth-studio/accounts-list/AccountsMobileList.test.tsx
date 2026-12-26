import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import type { AccountHealthSnapshot, GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { useAccountListState, type AccountListState } from '../useAccountListState';
import { AccountsMobileList } from './AccountsMobileList';
import type { AccountRowActionHandlers } from './useAccountListActions';

function makeListState(overrides: Partial<AccountListState> = {}): AccountListState {
  return {
    oauthAccountsCount: 0,
    saAccountsCount: 0,
    accTypeFilter: 'all',
    accPoolFilter: 'all',
    accSearch: '',
    accPageSize: 15,
    safeAccPage: 1,
    totalPages: 1,
    filteredAccounts: [],
    pagedAccounts: [],
    visiblePageNumbers: [1],
    selectedSaIds: [],
    liveSelectedSas: [],
    pagedSaIds: [],
    allPagedSasChecked: false,
    setTypeFilter: vi.fn(),
    setPoolFilter: vi.fn(),
    setSearch: vi.fn(),
    setPage: vi.fn(),
    setPageSize: vi.fn(),
    resetFilters: vi.fn(),
    toggleAllPagedSas: vi.fn(),
    toggleSaSelection: vi.fn(),
    clearSaSelection: vi.fn(),
    ...overrides,
  };
}

function makeActions(overrides: Partial<AccountRowActionHandlers> = {}): AccountRowActionHandlers {
  return {
    busyAccountId: '',
    onResetHealth: vi.fn(),
    onScanDrives: vi.fn(),
    onRemovePersonalDrive: vi.fn(),
    onAddPersonalDrive: vi.fn(),
    onEdit: vi.fn(),
    onDirectCleanup: vi.fn(),
    onDelete: vi.fn(),
    ...overrides,
  };
}

interface MobileListHarnessProps {
  totalAccounts?: number;
  accounts: GoogleAccount[];
  drives?: DriveRecord[];
  healthMap?: Map<string, AccountHealthSnapshot>;
  driveNamesById?: Map<string, string>;
  actions?: AccountRowActionHandlers;
}

function MobileListHarness({
  totalAccounts,
  accounts,
  drives = [],
  healthMap = new Map(),
  driveNamesById = new Map(),
  actions = makeActions(),
}: MobileListHarnessProps) {
  const listState = useAccountListState(accounts, []);
  return (
    <AccountsMobileList
      totalAccounts={totalAccounts ?? accounts.length}
      listState={listState}
      healthMap={healthMap}
      driveNamesById={driveNamesById}
      drives={drives}
      actions={actions}
    />
  );
}

describe('AccountsMobileList', () => {
  it('renders empty state when there are no accounts', () => {
    render(<MobileListHarness accounts={[]} />);

    expect(
      screen.getByText('暂无授权账号，点击上方「添加 OAuth 账号」或切到「批量导入 SA」导入凭证')
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('全选本页 SA 账号')).not.toBeInTheDocument();
  });

  it('renders filtered empty state and invokes resetFilters when clicked', async () => {
    const user = userEvent.setup();
    const resetFilters = vi.fn();
    const listState = makeListState({ resetFilters });

    render(
      <AccountsMobileList
        totalAccounts={3}
        listState={listState}
        healthMap={new Map()}
        driveNamesById={new Map()}
        drives={[]}
        actions={makeActions()}
      />
    );

    expect(screen.getByText('没有符合当前筛选条件的账号')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '重置筛选条件' }));
    expect(resetFilters).toHaveBeenCalledTimes(1);
  });

  it('renders mobile cards for OAuth and SA accounts and supports SA select-all', async () => {
    const user = userEvent.setup();
    const oauth = makeAccount({
      id: 'oauth-1',
      name: 'Primary OAuth',
      email: 'owner@example.com',
    });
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
    const personalDrive = makeDrive({
      drive_id: 'root',
      account_id: 'oauth-1',
      drive_name: 'My Personal Drive',
      is_team_drive: false,
    });
    const actions = makeActions({ busyAccountId: 'oauth-1' });

    render(
      <MobileListHarness accounts={[oauth, sa1, sa2]} drives={[personalDrive]} actions={actions} />
    );

    expect(screen.getByText('Primary OAuth')).toBeInTheDocument();
    expect(screen.getByText('sf-sa-01')).toBeInTheDocument();
    expect(screen.getByText('sf-sa-02')).toBeInTheDocument();

    const selectAllCheckbox = screen.getByLabelText('全选本页 SA 账号');
    expect(screen.getByText('全选本页 SA (2)')).toBeInTheDocument();
    expect(selectAllCheckbox).not.toBeChecked();

    await user.click(selectAllCheckbox);
    expect(selectAllCheckbox).toBeChecked();

    await user.click(selectAllCheckbox);
    expect(selectAllCheckbox).not.toBeChecked();
  });

  it('exposes list semantics, mixed select-all checkbox state on partial selection, and passes axe audit', async () => {
    const user = userEvent.setup();
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'sf-sa-01',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });
    const sa2 = makeAccount({
      id: 'sa-2',
      name: 'sf-sa-02',
      auth_type: 'service_account',
      sa_project_id: 'proj',
    });

    const { container } = render(<MobileListHarness accounts={[sa1, sa2]} />);

    const list = screen.getByRole('list', { name: '已授权账号列表' });
    expect(list).toBeInTheDocument();
    expect(screen.getAllByRole('listitem')).toHaveLength(2);

    const selectAll = screen.getByLabelText('全选本页 SA 账号') as HTMLInputElement;
    await user.click(screen.getByLabelText('选择 Service Account sf-sa-01'));
    expect(selectAll.indeterminate).toBe(true);
    expect(selectAll).toHaveAttribute('aria-checked', 'mixed');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
