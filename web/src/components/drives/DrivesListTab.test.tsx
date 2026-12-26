import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { DrivesListTab } from './DrivesListTab';
import type { DriveTreeController } from './useDriveTree';

function makeController(overrides: Partial<DriveTreeController> = {}): DriveTreeController {
  return {
    drives: [],
    accounts: [makeAccount()],
    pools: [],
    accountDriveRoles: [],
    activeJobs: [],
    jobsFetchedAt: Date.now(),
    pendingJobs: {},
    setPendingJobs: vi.fn(),
    driveActiveJobs: [],
    driveJobById: new Map(),
    controlDriveJob: vi.fn(async () => {}),
    onRefreshAll: vi.fn(async () => {}),
    triggerJobPoll: vi.fn(),
    scheduleJobPoll: vi.fn(),
    notify: vi.fn(),
    browseDrive: vi.fn(),
    openEditDriveModal: vi.fn(),
    loadDuplicates: vi.fn(async () => {}),
    ...overrides,
  } as unknown as DriveTreeController;
}

describe('DrivesListTab', () => {
  it('renders zero-state metric strip and neutral watch status when no drives exist', () => {
    render(
      <ConfirmProvider>
        <DrivesListTab ctrl={makeController({ drives: [], pools: [] })} />
      </ConfirmProvider>
    );

    expect(screen.getByText('已接入网盘', { selector: 'span' })).toBeInTheDocument();
    expect(screen.getByText('共享盘 0 · 个人盘 0')).toBeInTheDocument();
    expect(screen.getByText('未启用')).toBeInTheDocument();
    expect(screen.getByTitle('Push 覆盖率 0%')).toBeInTheDocument();
    expect(screen.getByText('0 个可用号池')).toBeInTheDocument();
    expect(screen.getByText('暂未添加网盘')).toBeInTheDocument();
  });

  it('computes team/personal counts, total nodes, active Push watch rate, and pooled drives', () => {
    const drives = [
      makeDrive({
        drive_id: 'drv-team',
        drive_name: 'Team Drive',
        is_team_drive: true,
        total_nodes: 1200,
        watch_channel_id: 'ch-1',
        pool_id: 'pool-1',
      }),
      makeDrive({
        drive_id: 'drv-personal',
        drive_name: 'Personal Drive',
        is_team_drive: false,
        total_nodes: 0,
        watch_channel_id: '',
        pool_id: '',
      }),
    ];

    render(
      <ConfirmProvider>
        <DrivesListTab
          ctrl={makeController({
            drives,
            pools: [makePool({ id: 'pool-1', name: 'SA Pool' })],
          })}
        />
      </ConfirmProvider>
    );

    expect(screen.getByText('共享盘 1 · 个人盘 1')).toBeInTheDocument();
    expect(screen.getAllByText('1,200').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('监听中')).toBeInTheDocument();
    expect(screen.getByTitle('Push 覆盖率 50%')).toBeInTheDocument();
    expect(screen.getByText('1 个可用号池')).toBeInTheDocument();
  });
});
