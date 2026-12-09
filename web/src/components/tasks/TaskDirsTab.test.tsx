import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask, TaskFolderMapping } from '../../types';
import { makeConfig, makeDrive, makeTask } from '../../test/fixtures';
import { TaskDirsTab } from './TaskDirsTab';

function Harness({
  initialTask,
  onChangeSpy,
  onSetMappingsSpy,
  onOpenDirPicker,
}: {
  initialTask: SyncTask;
  onChangeSpy?: (next: SyncTask) => void;
  onSetMappingsSpy?: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker?: (driveId: string) => void;
}) {
  const [editing, setEditing] = useState(initialTask);

  return (
    <TaskDirsTab
      editing={editing}
      drives={[
        makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive', total_nodes: 1200 }),
        makeDrive({ drive_id: 'drv-2', drive_name: 'Anime Drive', total_nodes: 500 }),
      ]}
      config={makeConfig({
        mount_checks: [
          {
            id: 'mc-1',
            name: 'Rclone Guard',
            enabled: true,
            sign_file: '/mnt/gd/.mounted',
            sign_file_url: '',
          },
        ],
      })}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
      onSetMappings={(next) => {
        setEditing((prev) => ({
          ...prev,
          folder_mappings: next,
          cloud_monitor_path: next[0]?.cloud_path || '/',
          cloud_monitor_folder_id: next[0]?.cloud_folder_id || '',
        }));
        onSetMappingsSpy?.(next);
      }}
      onOpenDirPicker={onOpenDirPicker ?? vi.fn()}
    />
  );
}

describe('TaskDirsTab', () => {
  it('updates task name, output dir, local mount root, mount check group, and resets mappings on drive change', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(<Harness initialTask={makeTask()} onChangeSpy={onChangeSpy} />);

    const nameInput = screen.getByLabelText(/任务名称/);
    await user.clear(nameInput);
    await user.type(nameInput, 'TV Library');
    expect(nameInput).toHaveValue('TV Library');

    const outputInput = screen.getByLabelText(/STRM 输出根目录/, { selector: 'input' });
    await user.clear(outputInput);
    await user.type(outputInput, '/Media/strm/TV');
    expect(outputInput).toHaveValue('/Media/strm/TV');

    const localMountInput = screen.getByLabelText(/本地挂载根目录/, { selector: 'input' });
    await user.clear(localMountInput);
    await user.type(localMountInput, '/mnt/rclone/tv');
    expect(localMountInput).toHaveValue('/mnt/rclone/tv');

    const mountCheckSelect = screen.getByLabelText(/掉盘检测组/, { selector: 'select' });
    await user.selectOptions(mountCheckSelect, 'mc-1');
    expect(mountCheckSelect).toHaveValue('mc-1');

    // Switching drive clears folder_mappings and resets cloud_monitor_path to '/'
    const driveSelect = screen.getByLabelText(/目标网盘/, { selector: 'select' });
    await user.selectOptions(driveSelect, 'drv-2');
    const lastCall = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastCall.drive_id).toBe('drv-2');
    expect(lastCall.folder_mappings).toEqual([]);
    expect(lastCall.cloud_monitor_path).toBe('/');
    expect(lastCall.cloud_monitor_folder_id).toBe('');
  });

  it('adds, edits, and removes folder mappings while keeping the last row non-deletable', async () => {
    const user = userEvent.setup();
    const onSetMappingsSpy = vi.fn();
    const onOpenDirPicker = vi.fn();

    render(
      <Harness
        initialTask={makeTask()}
        onSetMappingsSpy={onSetMappingsSpy}
        onOpenDirPicker={onOpenDirPicker}
      />
    );

    // Single row delete button is disabled with accessible label
    const deleteFirst = screen.getByRole('button', { name: '删除第 1 条目录映射' });
    expect(deleteFirst).toBeDisabled();

    // Open dir picker passes current drive_id
    await user.click(screen.getByRole('button', { name: /从网盘目录树勾选文件夹/ }));
    expect(onOpenDirPicker).toHaveBeenCalledWith('drv-1');

    // Add a second row
    await user.click(screen.getByRole('button', { name: /手动添加行/ }));
    const cloudInputs = screen.getAllByPlaceholderText(/\/动漫\/2026新番/);
    expect(cloudInputs).toHaveLength(2);
    expect(screen.getByRole('button', { name: '删除第 1 条目录映射' })).toBeEnabled();

    // Edit cloud_path clears cloud_folder_id and updates sub_dir
    await user.type(cloudInputs[1], '/Shows');
    const subDirInputs = screen.getAllByPlaceholderText(/留空直出根目录/);
    await user.type(subDirInputs[1], 'ShowsSub');

    const lastMappings = onSetMappingsSpy.mock.calls[
      onSetMappingsSpy.mock.calls.length - 1
    ]?.[0] as TaskFolderMapping[];
    expect(lastMappings[1]).toMatchObject({
      cloud_path: '/Shows',
      cloud_folder_id: '',
      strm_sub_dir: 'ShowsSub',
    });

    // Delete first row leaves only the second row
    await user.click(screen.getByRole('button', { name: '删除第 1 条目录映射' }));
    expect(screen.getAllByPlaceholderText(/\/动漫\/2026新番/)).toHaveLength(1);
    expect(screen.getByRole('button', { name: '删除第 1 条目录映射' })).toBeDisabled();
  });

  it('hides drive folder picker button when task is local-only (drive_id is empty)', () => {
    render(<Harness initialTask={makeTask({ drive_id: '' })} />);

    expect(
      screen.queryByRole('button', { name: /从网盘目录树勾选文件夹/ })
    ).not.toBeInTheDocument();
  });
});
