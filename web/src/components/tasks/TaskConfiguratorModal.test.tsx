import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { TaskConfiguratorModal } from './TaskConfiguratorModal';
import type { TaskEditTab } from './taskFormHelpers';

function ControlledConfigurator({
  initialTask,
  initialTab = 'dirs',
  onTabChange,
  onSave,
  onClose,
}: {
  initialTask: SyncTask;
  initialTab?: TaskEditTab;
  onTabChange?: (tab: TaskEditTab) => void;
  onSave?: () => void;
  onClose?: () => void;
}) {
  const [editing, setEditing] = useState(initialTask);
  const [tab, setTab] = useState<TaskEditTab>(initialTab);

  return (
    <TaskConfiguratorModal
      editing={editing}
      editTab={tab}
      drives={[makeDrive()]}
      pools={[makePool()]}
      accounts={[makeAccount()]}
      config={makeConfig()}
      onTabChange={(next) => {
        setTab(next);
        onTabChange?.(next);
      }}
      onChange={setEditing}
      onSetMappings={(next) =>
        setEditing((prev) => ({
          ...prev,
          folder_mappings: next,
          cloud_monitor_path: next[0]?.cloud_path || '/',
          cloud_monitor_folder_id: next[0]?.cloud_folder_id || '',
        }))
      }
      onOpenDirPicker={vi.fn()}
      onSave={onSave ?? vi.fn()}
      onClose={onClose ?? vi.fn()}
    />
  );
}

describe('TaskConfiguratorModal', () => {
  it('displays create vs edit title, accessible dialog/tabs semantics, and mapping count badge', () => {
    const newTask = makeTask({
      id: '',
      name: '新建同步任务',
      folder_mappings: [
        { cloud_path: '/A', cloud_folder_id: '1', strm_sub_dir: '', local_mount_path: '' },
        { cloud_path: '/B', cloud_folder_id: '2', strm_sub_dir: '', local_mount_path: '' },
      ],
    });

    const { rerender } = render(
      <TaskConfiguratorModal
        editing={newTask}
        editTab="dirs"
        drives={[makeDrive()]}
        pools={[]}
        accounts={[makeAccount()]}
        config={makeConfig()}
        onTabChange={vi.fn()}
        onChange={vi.fn()}
        onSetMappings={vi.fn()}
        onOpenDirPicker={vi.fn()}
        onSave={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '新建同步任务' })).toBeInTheDocument();
    expect(screen.getByRole('tablist')).toBeInTheDocument();

    const dirsTab = screen.getByRole('tab', { name: /目录映射/ });
    expect(dirsTab).toHaveAttribute('aria-selected', 'true');
    expect(dirsTab).toHaveTextContent('2');

    const editTask = makeTask({ id: 'task-99', name: '4K Collection' });
    rerender(
      <TaskConfiguratorModal
        editing={editTask}
        editTab="dirs"
        drives={[makeDrive()]}
        pools={[]}
        accounts={[makeAccount()]}
        config={makeConfig()}
        onTabChange={vi.fn()}
        onChange={vi.fn()}
        onSetMappings={vi.fn()}
        onOpenDirPicker={vi.fn()}
        onSave={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByRole('heading', { name: '编辑任务 - 4K Collection' })).toBeInTheDocument();
  });

  it('switches across all six configuration tabs and invokes footer callbacks', async () => {
    const user = userEvent.setup();
    const onTabChange = vi.fn();
    const onSave = vi.fn();
    const onClose = vi.fn();

    render(
      <ControlledConfigurator
        initialTask={makeTask()}
        onTabChange={onTabChange}
        onSave={onSave}
        onClose={onClose}
      />
    );

    // Initially on dirs tab
    expect(screen.getByLabelText(/任务名称/)).toBeInTheDocument();

    // Switch to schedule tab
    await user.click(screen.getByRole('tab', { name: '调度触发' }));
    expect(onTabChange).toHaveBeenLastCalledWith('schedule');
    expect(await screen.findByText('实时 Webhook 触发')).toBeInTheDocument();

    // Switch to strm tab
    await user.click(screen.getByRole('tab', { name: 'STRM 规则' }));
    expect(onTabChange).toHaveBeenLastCalledWith('strm');
    expect(await screen.findByText('内容生成模式')).toBeInTheDocument();

    // Switch to filter tab
    await user.click(screen.getByRole('tab', { name: '过滤条件' }));
    expect(onTabChange).toHaveBeenLastCalledWith('filter');
    expect(await screen.findByText('视频扩展名')).toBeInTheDocument();

    // Switch to meta tab
    await user.click(screen.getByRole('tab', { name: '元数据同步' }));
    expect(onTabChange).toHaveBeenLastCalledWith('meta');
    expect(await screen.findByRole('group', { name: '快速预设' })).toBeInTheDocument();

    // Switch to clean tab
    await user.click(screen.getByRole('tab', { name: '清理与保护' }));
    expect(onTabChange).toHaveBeenLastCalledWith('clean');
    expect(await screen.findByText('删除阈值拦截')).toBeInTheDocument();

    // Footer actions
    await user.click(screen.getByRole('button', { name: '保存任务' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders inline field errors, disables controls while saving, confirms dirty cancel, and passes axe', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    const { rerender } = render(
      <ConfirmProvider>
        <TaskConfiguratorModal
          editing={makeTask({ name: '', strm_output_dir: '' })}
          editTab="dirs"
          dirty
          saving={false}
          fieldErrors={{ name: '请填写任务名称', strm_output_dir: '请填写 STRM 输出根目录' }}
          drives={[makeDrive()]}
          pools={[makePool()]}
          accounts={[makeAccount()]}
          config={makeConfig()}
          onTabChange={vi.fn()}
          onChange={vi.fn()}
          onSetMappings={vi.fn()}
          onOpenDirPicker={vi.fn()}
          onSave={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(2);
    expect(screen.getByLabelText(/^任务名称/)).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText(/^STRM 输出根目录/, { selector: 'input' })).toHaveAttribute(
      'aria-invalid',
      'true'
    );

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    // Dirty cancel prompts ConfirmDialog
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    // Saving disables cancel and save buttons
    rerender(
      <ConfirmProvider>
        <TaskConfiguratorModal
          editing={makeTask()}
          editTab="dirs"
          dirty
          saving
          fieldErrors={{}}
          drives={[makeDrive()]}
          pools={[makePool()]}
          accounts={[makeAccount()]}
          config={makeConfig()}
          onTabChange={vi.fn()}
          onChange={vi.fn()}
          onSetMappings={vi.fn()}
          onOpenDirPicker={vi.fn()}
          onSave={vi.fn()}
          onClose={onClose}
        />
      </ConfirmProvider>
    );
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存中...' })).toBeDisabled();
  });
});
