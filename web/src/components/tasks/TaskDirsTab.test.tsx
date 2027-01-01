import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask, TaskFolderMapping } from '../../types/tasks';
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

  it('exposes optional per-mapping local_mount_path input with inline clear button', async () => {
    const user = userEvent.setup();
    const onSetMappingsSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          local_mount_root: '/mnt/rclone/new-gd',
          folder_mappings: [
            {
              cloud_path: '/动漫/2026新番',
              cloud_folder_id: 'fld-1',
              strm_sub_dir: '2026新番',
              local_mount_path: '/mnt/legacy/old-path',
            },
            {
              cloud_path: '/动漫/剧场版',
              cloud_folder_id: 'fld-2',
              strm_sub_dir: 'Movies',
              local_mount_path: '',
            },
          ],
        })}
        onSetMappingsSpy={onSetMappingsSpy}
      />
    );

    expect(screen.getByRole('columnheader', { name: '独立挂载路径 (可选)' })).toBeInTheDocument();

    const firstMountInput = screen.getByLabelText('第 1 条独立挂载路径');
    const secondMountInput = screen.getByLabelText('第 2 条独立挂载路径');
    expect(firstMountInput).toHaveValue('/mnt/legacy/old-path');
    expect(secondMountInput).toHaveValue('');
    expect(secondMountInput).toHaveAttribute('placeholder', '留空继承根目录');

    // Clear button appears only for non-empty override rows
    const clearFirstBtn = screen.getByRole('button', { name: '清空第 1 条独立挂载路径' });
    expect(
      screen.queryByRole('button', { name: '清空第 2 条独立挂载路径' })
    ).not.toBeInTheDocument();

    await user.click(clearFirstBtn);
    expect(firstMountInput).toHaveValue('');
    expect(
      screen.queryByRole('button', { name: '清空第 1 条独立挂载路径' })
    ).not.toBeInTheDocument();

    await user.type(secondMountInput, '/mnt/custom/movies');
    expect(secondMountInput).toHaveValue('/mnt/custom/movies');
    expect(screen.getByRole('button', { name: '清空第 2 条独立挂载路径' })).toBeInTheDocument();

    const lastMappings = onSetMappingsSpy.mock.calls[
      onSetMappingsSpy.mock.calls.length - 1
    ]?.[0] as TaskFolderMapping[];
    expect(lastMappings[0]?.local_mount_path).toBe('');
    expect(lastMappings[1]?.local_mount_path).toBe('/mnt/custom/movies');
  });

  it('preserves explicit mapping overrides when local_mount_root changes', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          local_mount_root: '/mnt/legacy',
          folder_mappings: [
            {
              cloud_path: '/Anime',
              cloud_folder_id: 'fld-1',
              strm_sub_dir: 'Anime',
              local_mount_path: '/mnt/legacy',
            },
            {
              cloud_path: '/Movies',
              cloud_folder_id: 'fld-2',
              strm_sub_dir: 'Movies',
              local_mount_path: '/mnt/dedicated/movies',
            },
          ],
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const localMountInput = screen.getByLabelText(/本地挂载根目录/, { selector: 'input' });
    await user.clear(localMountInput);
    await user.type(localMountInput, '/mnt/rclone/new');

    expect(screen.getByLabelText('第 1 条独立挂载路径')).toHaveValue('/mnt/legacy');
    expect(screen.getByLabelText('第 2 条独立挂载路径')).toHaveValue('/mnt/dedicated/movies');

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.local_mount_root).toBe('/mnt/rclone/new');
    expect(lastTask.folder_mappings?.[0]?.local_mount_path).toBe('/mnt/legacy');
    expect(lastTask.folder_mappings?.[1]?.local_mount_path).toBe('/mnt/dedicated/movies');
  });

  it('shows local STRM preview and offers a one-click fix when duplicate trailing segments are detected', async () => {
    const user = userEvent.setup();
    render(
      <Harness
        initialTask={makeTask({
          drive_id: 'drv-1',
          strm_mode: 'local',
          strm_output_dir: '/E/Drama',
          local_mount_root: '/Y/Drama',
          folder_mappings: [
            {
              cloud_path: '/Movies Drive/EMBY/Drama',
              cloud_folder_id: 'fld-drama',
              strm_sub_dir: '',
              local_mount_path: '',
            },
          ],
        })}
      />
    );

    expect(screen.getByText('/Y/Drama/EMBY/Drama/示例剧集/S01E01.mkv')).toBeInTheDocument();
    const fixBtn = screen.getByRole('button', { name: '独立挂载路径设为 /Y/Drama' });
    await user.click(fixBtn);

    expect(screen.getByLabelText('第 1 条独立挂载路径')).toHaveValue('/Y/Drama');
    expect(screen.getByText('/Y/Drama/示例剧集/S01E01.mkv')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '独立挂载路径设为 /Y/Drama' })
    ).not.toBeInTheDocument();
  });

  it('renders a sentinel option and inline error for missing mount_check_group_id and allows unbinding when no rules exist', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    function EmptyRulesHarness() {
      const [editing, setEditing] = useState(makeTask({ mount_check_group_id: 'deleted-rule-99' }));
      return (
        <TaskDirsTab
          editing={editing}
          drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
          config={makeConfig({ mount_checks: [] })}
          onChange={(next) => {
            setEditing(next);
            onChangeSpy(next);
          }}
          onSetMappings={vi.fn()}
          onOpenDirPicker={vi.fn()}
        />
      );
    }

    render(<EmptyRulesHarness />);

    const mountCheckSelect = screen.getByLabelText(/掉盘检测组/, { selector: 'select' });
    expect(mountCheckSelect).toHaveValue('deleted-rule-99');
    expect(mountCheckSelect).toHaveAttribute('aria-invalid', 'true');
    expect(
      screen.getByRole('option', { name: /已删除的检测组 \(deleted-rule-99\)/ })
    ).toBeInTheDocument();
    expect(screen.getByText(/deleted-rule-99.*已不存在/)).toBeInTheDocument();

    // Selecting "不启用" fires onChange even when config.mount_checks is empty.
    await user.selectOptions(mountCheckSelect, '');
    expect(onChangeSpy).toHaveBeenCalledTimes(1);
    expect((onChangeSpy.mock.calls[0][0] as SyncTask).mount_check_group_id).toBe('');
    expect(mountCheckSelect).toHaveValue('');
    expect(mountCheckSelect).not.toHaveAttribute('aria-invalid', 'true');
    expect(
      screen.queryByRole('option', { name: /已删除的检测组 \(deleted-rule-99\)/ })
    ).not.toBeInTheDocument();
  });

  it('marks the first mapping cloud_path input aria-invalid when fieldErrors.folder_mappings is set', () => {
    render(
      <TaskDirsTab
        editing={makeTask({
          folder_mappings: [
            {
              cloud_path: '',
              cloud_folder_id: '',
              strm_sub_dir: '',
              local_mount_path: '',
            },
          ],
        })}
        drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
        config={makeConfig()}
        fieldErrors={{ folder_mappings: '请至少填写一条监控目录路径' }}
        onChange={vi.fn()}
        onSetMappings={vi.fn()}
        onOpenDirPicker={vi.fn()}
      />
    );

    expect(screen.getByLabelText('第 1 条网盘源目录路径')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('请至少填写一条监控目录路径')).toBeInTheDocument();
  });
});
