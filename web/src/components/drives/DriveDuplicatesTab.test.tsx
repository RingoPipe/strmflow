import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { DriveDuplicatesSummary, DuplicateSiblingGroup } from '../../types/drives';
import { makeDrive } from '../../test/fixtures';
import { DriveDuplicatesTab } from './DriveDuplicatesTab';
import type { DriveTreeController } from './useDriveTree';

function makeDuplicateGroup(overrides: Partial<DuplicateSiblingGroup> = {}): DuplicateSiblingGroup {
  return {
    drive_id: 'drv-1',
    parent_id: 'root',
    parent_path: '/Movies',
    name: 'Inception',
    is_dir: true,
    count: 2,
    node_ids: ['n-1', 'n-2'],
    conflict_kind: 'dir_duplicate',
    nodes: [
      {
        id: 'n-1',
        size: 0,
        md5_checksum: '',
        modified_time: 1700000000,
        mime_type: 'application/vnd.google-apps.folder',
        child_count: 5,
      },
      {
        id: 'n-2',
        size: 0,
        md5_checksum: '',
        modified_time: 1700000100,
        mime_type: 'application/vnd.google-apps.folder',
        child_count: 1,
      },
    ],
    ...overrides,
  };
}

function makeSummary(overrides: Partial<DriveDuplicatesSummary> = {}): DriveDuplicatesSummary {
  return {
    groups: [makeDuplicateGroup()],
    total_duplicate_groups: 9,
    duplicate_dir_groups: 2,
    duplicate_file_identical_groups: 3,
    duplicate_file_mismatch_groups: 1,
    duplicate_file_zero_groups: 4,
    standalone_zero_byte_files: 11,
    empty_dirs: 6,
    account_read_only: false,
    ...overrides,
  };
}

function makeCtrl(overrides: Partial<DriveTreeController> = {}): DriveTreeController {
  const drives = [
    makeDrive({ drive_id: 'drv-1', drive_name: 'Drive Alpha' }),
    makeDrive({ drive_id: 'drv-2', drive_name: 'Drive Beta' }),
  ];
  const group = makeDuplicateGroup();
  return {
    drives,
    dupDriveId: 'drv-1',
    dupSummary: makeSummary(),
    dupFilter: 'all',
    setDupFilter: vi.fn(),
    loadingDup: false,
    setShowDedupeModal: vi.fn(),
    setDedupeReport: vi.fn(),
    loadDuplicates: vi.fn().mockResolvedValue(undefined),
    duplicates: [group],
    filteredDuplicates: [group],
    ...overrides,
  } as unknown as DriveTreeController;
}

describe('DriveDuplicatesTab', () => {
  it('switches drives, changes filters, rescans, and opens the dedupe modal', async () => {
    const user = userEvent.setup();
    const ctrl = makeCtrl();

    render(<DriveDuplicatesTab ctrl={ctrl} />);

    const driveSelect = screen.getByDisplayValue('Drive Alpha');
    const filterSelect = screen.getByDisplayValue('全部重名项 (1)');

    expect(driveSelect).toHaveValue('drv-1');
    expect(filterSelect).toHaveValue('all');

    // Switch drive clears dedupe report and reloads duplicates
    await user.selectOptions(driveSelect, 'drv-2');
    expect(ctrl.setDedupeReport).toHaveBeenCalledWith(null);
    expect(ctrl.loadDuplicates).toHaveBeenCalledWith('drv-2');

    // Switch filter invokes setDupFilter
    await user.selectOptions(filterSelect, 'file_size_mismatch');
    expect(ctrl.setDupFilter).toHaveBeenCalledWith('file_size_mismatch');

    // Click rescan
    await user.click(screen.getByRole('button', { name: /重新扫描/ }));
    expect(ctrl.loadDuplicates).toHaveBeenCalledWith('drv-1');

    // Click open dedupe modal
    await user.click(screen.getByRole('button', { name: /一键整合/ }));
    expect(ctrl.setDedupeReport).toHaveBeenCalledWith(null);
    expect(ctrl.setShowDedupeModal).toHaveBeenCalledWith(true);
  });

  it('renders 6 summary cards and wires the 4 clickable cards to filter setters', async () => {
    const user = userEvent.setup();
    const ctrl = makeCtrl();

    render(<DriveDuplicatesTab ctrl={ctrl} />);

    expect(screen.getByText('全盘 0B 空文件')).toBeInTheDocument();
    expect(screen.getByText('11')).toBeInTheDocument();
    expect(screen.getByText('全盘空目录')).toBeInTheDocument();
    expect(screen.getByText('6')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /同名目录（优先合并）/ }));
    expect(ctrl.setDupFilter).toHaveBeenCalledWith('dir_duplicate');

    await user.click(screen.getByRole('button', { name: /同名同大小文件/ }));
    expect(ctrl.setDupFilter).toHaveBeenCalledWith('file_identical');

    await user.click(screen.getByRole('button', { name: /同名但大小不同/ }));
    expect(ctrl.setDupFilter).toHaveBeenCalledWith('file_size_mismatch');

    await user.click(screen.getByRole('button', { name: /重名含 0B 空文件/ }));
    expect(ctrl.setDupFilter).toHaveBeenCalledWith('file_has_zero_byte');
  });

  it('disables dedupe button when dupDriveId is empty and hides summary grid when dupSummary is null', () => {
    const ctrl = makeCtrl({
      dupDriveId: '',
      dupSummary: null,
      duplicates: [],
      filteredDuplicates: [],
    });

    render(<DriveDuplicatesTab ctrl={ctrl} />);

    expect(screen.getByRole('button', { name: /一键整合/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /重新扫描/ })).toBeDisabled();
    expect(screen.queryByText('全盘 0B 空文件')).not.toBeInTheDocument();
    expect(screen.queryByText('全盘空目录')).not.toBeInTheDocument();
  });

  it('exposes aria-pressed on summary filter cards and disables rescan while loadingDup is true', () => {
    const ctrl = makeCtrl({
      dupFilter: 'file_size_mismatch',
      loadingDup: true,
    });

    render(<DriveDuplicatesTab ctrl={ctrl} />);

    expect(screen.getByRole('button', { name: /重新扫描/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /重新扫描/ })).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('button', { name: /同名但大小不同/ })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    expect(screen.getByRole('button', { name: /同名目录（优先合并）/ })).toHaveAttribute(
      'aria-pressed',
      'false'
    );
  });

  it('renders disabled drive select with accessible fallback option when drives list is empty', () => {
    const ctrl = makeCtrl({
      drives: [],
      dupDriveId: '',
      dupSummary: null,
      duplicates: [],
      filteredDuplicates: [],
    });

    render(<DriveDuplicatesTab ctrl={ctrl} />);

    const driveSelect = screen.getByRole('combobox', { name: '选择重名检测网盘' });
    expect(driveSelect).toBeDisabled();
    expect(driveSelect).toHaveTextContent('暂无可用网盘');
  });
});
