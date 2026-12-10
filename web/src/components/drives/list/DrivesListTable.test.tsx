import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import { DrivesListTable } from './DrivesListTable';
import type { DriveRowActionHandlers } from './driveListTypes';

function makeActions(overrides: Partial<DriveRowActionHandlers> = {}): DriveRowActionHandlers {
  return {
    onBrowse: vi.fn(),
    onIncrementalSync: vi.fn().mockResolvedValue(undefined),
    onFullTreePull: vi.fn().mockResolvedValue(undefined),
    onToggleWatch: vi.fn().mockResolvedValue(undefined),
    onLoadDuplicates: vi.fn(),
    onEditDrive: vi.fn(),
    onDeleteDrive: vi.fn().mockResolvedValue(undefined),
    onControlJob: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

describe('DrivesListTable', () => {
  it('renders column headers and empty state when drives list is empty', async () => {
    const { container } = render(
      <DrivesListTable
        drives={[]}
        accounts={[]}
        pools={[]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={makeActions()}
      />
    );

    expect(screen.getByRole('columnheader', { name: '网盘名称 / Drive ID' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '所属账号' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '索引节点数 / 同步进度' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '游标 / Push 状态' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '备注' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '操作' })).toBeInTheDocument();
    expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders drive rows, wires actions, and passes axe accessibility audit', async () => {
    const user = userEvent.setup();
    const actions = makeActions();
    const driveA = makeDrive({ drive_id: 'drv-a', drive_name: 'Movies Drive', total_nodes: 320 });
    const driveB = makeDrive({
      drive_id: 'drv-b',
      drive_name: 'TV Drive',
      pool_id: 'pool-1',
      total_nodes: 890,
      remark: '4K 库',
    });

    const { container } = render(
      <DrivesListTable
        drives={[driveA, driveB]}
        accounts={[makeAccount()]}
        pools={[makePool({ id: 'pool-1', name: 'SA Pool 1' })]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        actions={actions}
      />
    );

    expect(screen.getByText('Movies Drive')).toBeInTheDocument();
    expect(screen.getByText('TV Drive')).toBeInTheDocument();
    expect(screen.getByText('4K 库')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '移除网盘 TV Drive' }));
    expect(actions.onDeleteDrive).toHaveBeenCalledWith(driveB);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
