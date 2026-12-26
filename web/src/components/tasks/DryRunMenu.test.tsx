import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeTask } from '../../test/fixtures';
import { DryRunMenu } from './DryRunMenu';

describe('DryRunMenu', () => {
  it('renders trigger closed by default, opens via keyboard, runs selected mode, and restores focus to trigger', async () => {
    const user = userEvent.setup();
    const onRunDryRun = vi.fn();
    const task = makeTask({
      id: 'task-1',
      name: 'Movies Sync',
      drive_id: 'drv-1',
      local_mount_root: '/mnt/gd/Movies',
    });

    render(<DryRunMenu task={task} onRunDryRun={onRunDryRun} />);

    const trigger = screen.getByRole('button', { name: /演练/ });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveAttribute('aria-expanded', 'false');

    // Open with keyboard and verify initial focus + axe compliance
    trigger.focus();
    await user.keyboard('{Enter}');

    const menu = screen.getByRole('menu', { name: 'Movies Sync 演练选项' });
    expect(menu).toBeInTheDocument();
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('menuitem', { name: '演练 · 树同步' })).toHaveFocus();

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    // Activate first mode via Enter -> closes menu and restores focus to trigger
    await user.keyboard('{Enter}');
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'full_tree');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    // Open again and select incremental mode
    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: '演练 · 增量变更' }));
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'incremental_api');
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });

    // Open again and select local mode
    await user.click(trigger);
    await user.click(screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' }));
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'full_local');
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });
  });

  it('hides cloud options for local-only tasks and hides local option when local_mount_root is empty', async () => {
    const user = userEvent.setup();
    const localOnlyTask = makeTask({
      name: 'Local Only',
      drive_id: '',
      local_mount_root: '/mnt/local',
    });

    const { rerender } = render(<DryRunMenu task={localOnlyTask} onRunDryRun={vi.fn()} />);

    await user.click(screen.getByRole('button', { name: /演练/ }));
    expect(screen.queryByRole('menuitem', { name: '演练 · 树同步' })).not.toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 增量变更' })).not.toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' })).toBeInTheDocument();

    const cloudOnlyTask = makeTask({
      name: 'Cloud Only',
      drive_id: 'drv-1',
      local_mount_root: '',
      folder_mappings: [],
    });

    rerender(<DryRunMenu task={cloudOnlyTask} onRunDryRun={vi.fn()} />);

    expect(screen.getByRole('menuitem', { name: '演练 · 树同步' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '演练 · 增量变更' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 扫本地挂载' })).not.toBeInTheDocument();
  });

  it('restores focus to trigger on Escape and moves focus to adjacent controls on Tab/Shift+Tab', async () => {
    const user = userEvent.setup();
    const task = makeTask({ drive_id: 'drv-1' });

    render(
      <div>
        <button type="button">前置按钮</button>
        <DryRunMenu task={task} onRunDryRun={vi.fn()} />
        <button type="button">后续按钮</button>
      </div>
    );

    const prevButton = screen.getByRole('button', { name: '前置按钮' });
    const trigger = screen.getByRole('button', { name: /演练/ });
    const nextButton = screen.getByRole('button', { name: '后续按钮' });

    // Escape restores focus to trigger
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    // Tab closes menu and moves focus to the next tabbable button (never document.body)
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Tab}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(nextButton).toHaveFocus();
    });

    // Shift+Tab closes menu and moves focus to the previous tabbable button
    await user.click(trigger);
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.keyboard('{Shift>}{Tab}{/Shift}');
    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(prevButton).toHaveFocus();
    });
  });

  it('forwards disabled state to Radix DropdownMenu.Trigger so data-disabled is emitted', () => {
    const task = makeTask({ drive_id: 'drv-1' });
    render(<DryRunMenu task={task} disabled onRunDryRun={vi.fn()} />);

    const trigger = screen.getByRole('button', { name: /演练/ });
    expect(trigger).toBeDisabled();
    expect(trigger).toHaveAttribute('data-disabled', '');
  });

  it('shows local dry-run option for pure-local and drive-backed per-mapping mount tasks', async () => {
    const user = userEvent.setup();
    const onRunDryRun = vi.fn();
    const pureLocalPerMapping = makeTask({
      name: 'Per-Mapping Local Only',
      drive_id: '',
      local_mount_root: '',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: '',
          strm_sub_dir: 'movies',
          local_mount_path: '/mnt/rclone/movies',
        },
      ],
    });

    const { rerender } = render(
      <DryRunMenu task={pureLocalPerMapping} onRunDryRun={onRunDryRun} />
    );

    await user.click(screen.getByRole('button', { name: /演练/ }));
    expect(screen.queryByRole('menuitem', { name: '演练 · 树同步' })).not.toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 增量变更' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' }));
    expect(onRunDryRun).toHaveBeenLastCalledWith(pureLocalPerMapping, 'full_local');

    const driveBackedPerMapping = makeTask({
      name: 'Per-Mapping Drive Backed',
      drive_id: 'drv-1',
      local_mount_root: '   ',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: 'movies',
          local_mount_path: '',
        },
        {
          cloud_path: '/TV',
          cloud_folder_id: 'f2',
          strm_sub_dir: 'tv',
          local_mount_path: '/mnt/rclone/tv',
        },
      ],
    });

    rerender(<DryRunMenu task={driveBackedPerMapping} onRunDryRun={onRunDryRun} />);

    await user.click(screen.getByRole('button', { name: /演练/ }));
    expect(screen.getByRole('menuitem', { name: '演练 · 树同步' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '演练 · 增量变更' })).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' }));
    expect(onRunDryRun).toHaveBeenLastCalledWith(driveBackedPerMapping, 'full_local');

    const whitespaceOnlyMounts = makeTask({
      name: 'Whitespace Mounts',
      drive_id: 'drv-1',
      local_mount_root: '   ',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: 'movies',
          local_mount_path: '  \t ',
        },
      ],
    });

    rerender(<DryRunMenu task={whitespaceOnlyMounts} onRunDryRun={onRunDryRun} />);

    await user.click(screen.getByRole('button', { name: /演练/ }));
    expect(screen.getByRole('menuitem', { name: '演练 · 树同步' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 扫本地挂载' })).not.toBeInTheDocument();
  });

  it('exposes task-scoped trigger label and disables trigger when task has no drive or local mount target', () => {
    const emptyTargetTask = makeTask({
      name: 'Unbound Task',
      drive_id: '',
      local_mount_root: '',
      folder_mappings: [],
    });

    render(<DryRunMenu task={emptyTargetTask} onRunDryRun={vi.fn()} />);

    const trigger = screen.getByRole('button', { name: 'Unbound Task 演练' });
    expect(trigger).toBeDisabled();
  });
});
