import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeTask } from '../../test/fixtures';
import { DryRunMenu } from './DryRunMenu';

describe('DryRunMenu', () => {
  it('renders nothing when menu is null', () => {
    render(<DryRunMenu menu={null} onClose={vi.fn()} onRunDryRun={vi.fn()} />);

    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('renders cloud and local dry-run options and fires callbacks on selection', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRunDryRun = vi.fn();
    const task = makeTask({
      id: 'task-1',
      name: 'Movies Sync',
      drive_id: 'drv-1',
      local_mount_root: '/mnt/gd/Movies',
    });

    render(
      <DryRunMenu
        menu={{ task, top: 100, left: 200 }}
        onClose={onClose}
        onRunDryRun={onRunDryRun}
      />
    );

    const menu = screen.getByRole('menu', { name: 'Movies Sync 演练选项' });
    expect(menu).toBeInTheDocument();

    const fullTreeBtn = screen.getByRole('menuitem', { name: '演练 · 树同步' });
    const incrementalBtn = screen.getByRole('menuitem', { name: '演练 · 增量变更' });
    const localBtn = screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' });

    await user.click(fullTreeBtn);
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'full_tree');

    await user.click(incrementalBtn);
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'incremental_api');

    await user.click(localBtn);
    expect(onRunDryRun).toHaveBeenLastCalledWith(task, 'full_local');
  });

  it('hides cloud options for local-only tasks and hides local option when local_mount_root is empty', () => {
    const localOnlyTask = makeTask({
      name: 'Local Only',
      drive_id: '',
      local_mount_root: '/mnt/local',
    });

    const { rerender } = render(
      <DryRunMenu
        menu={{ task: localOnlyTask, top: 10, left: 20 }}
        onClose={vi.fn()}
        onRunDryRun={vi.fn()}
      />
    );

    expect(screen.queryByRole('menuitem', { name: '演练 · 树同步' })).not.toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 增量变更' })).not.toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '演练 · 扫本地挂载' })).toBeInTheDocument();

    const cloudOnlyTask = makeTask({
      name: 'Cloud Only',
      drive_id: 'drv-1',
      local_mount_root: '',
    });

    rerender(
      <DryRunMenu
        menu={{ task: cloudOnlyTask, top: 10, left: 20 }}
        onClose={vi.fn()}
        onRunDryRun={vi.fn()}
      />
    );

    expect(screen.getByRole('menuitem', { name: '演练 · 树同步' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '演练 · 增量变更' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '演练 · 扫本地挂载' })).not.toBeInTheDocument();
  });

  it('invokes onClose when Escape is pressed', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const task = makeTask({ drive_id: 'drv-1' });

    render(
      <DryRunMenu menu={{ task, top: 10, left: 20 }} onClose={onClose} onRunDryRun={vi.fn()} />
    );

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
