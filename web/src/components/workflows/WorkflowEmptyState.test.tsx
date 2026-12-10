import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeDrive, makeTask } from '../../test/fixtures';
import { WorkflowEmptyState } from './WorkflowEmptyState';

describe('WorkflowEmptyState', () => {
  it('renders intro copy, triggers starter template or blank workflow creation, and passes axe audit', async () => {
    const user = userEvent.setup();
    const onCreateWorkflow = vi.fn();
    const drives = [makeDrive({ drive_id: 'drv-empty-1' })];
    const tasks = [makeTask({ id: 'task-empty-1' })];

    const { container } = render(
      <WorkflowEmptyState drives={drives} tasks={tasks} onCreateWorkflow={onCreateWorkflow} />
    );

    expect(screen.getByText('可视化 DAG 工作流编排')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /创建「每晚拉树 \+ 树同步」模板/ }));
    expect(onCreateWorkflow).toHaveBeenCalledTimes(1);
    const createdTpl = onCreateWorkflow.mock.calls[0][0];
    expect(
      createdTpl.nodes.find((n: { kind: string }) => n.kind === 'drive_pull_tree').config.drive_id
    ).toBe('drv-empty-1');
    expect(
      createdTpl.nodes.find((n: { kind: string }) => n.kind === 'task_sync').config.task_id
    ).toBe('task-empty-1');

    await user.click(screen.getByRole('button', { name: /新建空白画布/ }));
    expect(onCreateWorkflow).toHaveBeenCalledTimes(2);
    expect(onCreateWorkflow.mock.calls[1]).toEqual([]);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
