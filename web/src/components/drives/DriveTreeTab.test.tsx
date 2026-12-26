import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { CloudNode } from '../../types/drives';
import type { TaskFolderMapping } from '../../types/tasks';
import { makeDrive } from '../../test/fixtures';
import type { DriveTreeController } from './useDriveTree';
import { DriveTreeTab } from './DriveTreeTab';

function makeNode(overrides: Partial<CloudNode> = {}): CloudNode {
  return {
    id: 'node-1',
    drive_id: 'drv-1',
    parent_id: 'drv-1',
    name: 'Movies',
    mime_type: 'application/vnd.google-apps.folder',
    is_dir: true,
    size: 0,
    md5_checksum: '',
    modified_time: 1700000000,
    ...overrides,
  };
}

function makeCtrl(overrides: Partial<DriveTreeController> = {}): DriveTreeController {
  const drives = [
    makeDrive({ drive_id: 'drv-1', drive_name: 'Drive A', total_nodes: 1200 }),
    makeDrive({ drive_id: 'drv-2', drive_name: 'Drive B', total_nodes: 50 }),
  ];
  const selectedMap = overrides.selectedMap ?? {};
  return {
    drives,
    onCreateTaskFromFolders: vi.fn(),
    browserDriveId: 'drv-1',
    currentPath: '/',
    breadcrumbs: [{ id: 'drv-1', name: 'Drive A' }],
    treeItems: [],
    loadingTree: false,
    selectedMap,
    setSelectedMap: vi.fn(),
    browseDrive: vi.fn().mockResolvedValue(undefined),
    toggleSelectFolder: vi.fn(),
    selectedList: Object.values(selectedMap),
    ...overrides,
  } as unknown as DriveTreeController;
}

describe('DriveTreeTab', () => {
  it('renders loading and empty states cleanly', () => {
    const { rerender } = render(<DriveTreeTab ctrl={makeCtrl({ loadingTree: true })} />);
    expect(screen.getByText('加载中...')).toBeInTheDocument();

    rerender(<DriveTreeTab ctrl={makeCtrl({ loadingTree: false, treeItems: [] })} />);
    expect(screen.getByText('空目录')).toBeInTheDocument();
  });

  it('renders folder and file rows with accessible checkboxes, formatted sizes, and row task actions', async () => {
    const user = userEvent.setup();
    const folder = makeNode({ id: 'dir-4k', name: '4K', is_dir: true });
    const file = makeNode({
      id: 'file-1',
      name: 'Matrix.mkv',
      is_dir: false,
      size: 1024 * 1024 * 512,
    });
    const ctrl = makeCtrl({
      currentPath: '/Movies',
      breadcrumbs: [
        { id: 'drv-1', name: 'Drive A' },
        { id: 'dir-movies', name: 'Movies' },
      ],
      treeItems: [folder, file],
    });

    render(<DriveTreeTab ctrl={ctrl} />);

    // Folder has checkbox, clickable button, '-' size, and row-level create button
    const checkbox = screen.getByRole('checkbox', { name: '选择文件夹 4K' });
    expect(checkbox).not.toBeChecked();
    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('dir-4k')).toBeInTheDocument();

    // File has no checkbox, shows formatted size, and only 1 "创建任务" button exists (for folder)
    expect(screen.getAllByRole('checkbox')).toHaveLength(1);
    expect(screen.getByText('Matrix.mkv')).toBeInTheDocument();
    expect(screen.getByText('512.00 MB')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: '创建任务' })).toHaveLength(1);

    // Toggle folder checkbox
    await user.click(checkbox);
    expect(ctrl.toggleSelectFolder).toHaveBeenCalledWith(folder);

    // Click folder name to drill down
    await user.click(screen.getByRole('button', { name: '4K' }));
    expect(ctrl.browseDrive).toHaveBeenCalledWith(ctrl.drives[0], 'dir-4k', '4K');

    // Click breadcrumb to navigate up
    await user.click(screen.getByRole('button', { name: 'Drive A' }));
    expect(ctrl.browseDrive).toHaveBeenCalledWith(ctrl.drives[0], 'drv-1', 'Drive A');

    // Click row-level "创建任务" computes nested cloud_path
    await user.click(screen.getByRole('button', { name: '创建任务' }));
    expect(ctrl.onCreateTaskFromFolders).toHaveBeenCalledWith('drv-1', [
      {
        cloud_path: '/Movies/4K',
        cloud_folder_id: 'dir-4k',
        strm_sub_dir: '4K',
        local_mount_path: '',
      },
    ]);
  });

  it('clears selection and browses when switching drives, and supports batch task creation', async () => {
    const user = userEvent.setup();
    const mapping: TaskFolderMapping = {
      cloud_path: '/Anime',
      cloud_folder_id: 'dir-anime',
      strm_sub_dir: 'Anime',
      local_mount_path: '',
    };
    const ctrl = makeCtrl({
      selectedMap: { 'dir-anime': mapping },
      selectedList: [mapping],
    });

    render(<DriveTreeTab ctrl={ctrl} />);

    const batchBtn = screen.getByRole('button', { name: /以勾选的 1 个文件夹新建任务/ });
    expect(batchBtn).toBeEnabled();
    await user.click(batchBtn);
    expect(ctrl.onCreateTaskFromFolders).toHaveBeenCalledWith('drv-1', [mapping]);

    // Switch drive via selector
    await user.selectOptions(screen.getByRole('combobox'), 'drv-2');
    expect(ctrl.setSelectedMap).toHaveBeenCalledWith({});
    expect(ctrl.browseDrive).toHaveBeenCalledWith(ctrl.drives[1]);
  });

  it('disables folder drill-down when currentDrive is missing and passes axe audit', async () => {
    const folder = makeNode({ id: 'dir-orphan', name: 'Orphan', is_dir: true });
    const ctrl = makeCtrl({
      browserDriveId: 'drv-missing',
      treeItems: [folder],
    });

    const { container } = render(<DriveTreeTab ctrl={ctrl} />);

    expect(screen.getByRole('button', { name: 'Orphan' })).toBeDisabled();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders disabled drive select with fallback option when drives list is empty', () => {
    const ctrl = makeCtrl({
      drives: [],
      browserDriveId: '',
      breadcrumbs: [],
      treeItems: [],
    });

    render(<DriveTreeTab ctrl={ctrl} />);

    const driveSelect = screen.getByRole('combobox', { name: '选择浏览网盘' });
    expect(driveSelect).toBeDisabled();
    expect(driveSelect).toHaveTextContent('暂无可用网盘');
  });
});
