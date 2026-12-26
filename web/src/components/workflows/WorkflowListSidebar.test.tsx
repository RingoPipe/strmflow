import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeDrive, makeTask, makeWorkflow } from '../../test/fixtures';
import { WorkflowListSidebar } from './WorkflowListSidebar';

describe('WorkflowListSidebar', () => {
  it('renders workflow items with active aria-current, metadata, and passes axe audit', async () => {
    const user = userEvent.setup();
    const wf1 = makeWorkflow({
      id: 'wf-1',
      name: 'Nightly Sync',
      enabled: true,
      last_status: 'success',
    });
    const wf2 = makeWorkflow({
      id: 'wf-2',
      name: 'Manual Cleanup',
      enabled: false,
      last_status: '',
      edges: [],
    });
    const onSelectWorkflow = vi.fn();
    const onCreateWorkflow = vi.fn();
    const onToggleTemplates = vi.fn();

    const { container } = render(
      <WorkflowListSidebar
        workflows={[wf1, wf2]}
        activeId="wf-1"
        showTemplates={false}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onToggleTemplates={onToggleTemplates}
        onSelectWorkflow={onSelectWorkflow}
        onCreateWorkflow={onCreateWorkflow}
      />
    );

    const heading = screen.getByRole('heading', { level: 2, name: '工作流列表 (2)' });
    expect(heading).toBeInTheDocument();
    const sidebarRegion = screen.getByRole('region', { name: '工作流列表 (2)' });
    expect(sidebarRegion.tagName).toBe('SECTION');
    expect(sidebarRegion).toHaveAttribute('aria-labelledby', heading.id);

    const wf1Btn = screen.getByRole('button', { name: /Nightly Sync/ });
    const wf2Btn = screen.getByRole('button', { name: /Manual Cleanup/ });
    expect(wf1Btn).toHaveAttribute('aria-current', 'true');
    expect(wf2Btn).not.toHaveAttribute('aria-current');
    expect(wf1Btn).toHaveTextContent('已启用');
    expect(wf2Btn).toHaveTextContent('已停用');
    expect(wf1Btn.querySelector('.bg-indicator-good')).toBeInTheDocument();
    expect(wf2Btn.querySelector('.bg-indicator-neutral')).toBeInTheDocument();
    expect(container.querySelector('.bg-ink-faint')).not.toBeInTheDocument();
    expect(wf1Btn).toHaveTextContent('2 节点 · 1 连线');
    expect(wf1Btn).toHaveTextContent('success');
    expect(wf2Btn).toHaveTextContent('未运行');

    await user.click(wf2Btn);
    expect(onSelectWorkflow).toHaveBeenCalledWith(wf2);

    await user.click(screen.getByRole('button', { name: '新建空白工作流' }));
    expect(onCreateWorkflow).toHaveBeenCalledWith();

    const templateBtn = screen.getByRole('button', { name: /模板/ });
    expect(templateBtn).toHaveAttribute('aria-expanded', 'false');
    await user.click(templateBtn);
    expect(onToggleTemplates).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders empty state import CTA and all 3 built-in starter templates when expanded', async () => {
    const user = userEvent.setup();
    const onCreateWorkflow = vi.fn();
    const drives = [makeDrive({ drive_id: 'drv-tpl' })];
    const tasks = [makeTask({ id: 'task-tpl' })];

    const { container } = render(
      <WorkflowListSidebar
        workflows={[]}
        activeId=""
        showTemplates={true}
        drives={drives}
        tasks={tasks}
        onToggleTemplates={vi.fn()}
        onSelectWorkflow={vi.fn()}
        onCreateWorkflow={onCreateWorkflow}
      />
    );

    expect(screen.getByText('还没有工作流')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /导入示例模板/ }));
    expect(onCreateWorkflow).toHaveBeenLastCalledWith(
      expect.objectContaining({
        name: expect.stringContaining('全量拉树'),
      })
    );

    await user.click(screen.getByRole('button', { name: /Webhook 触发重名体检/ }));
    expect(onCreateWorkflow).toHaveBeenLastCalledWith(
      expect.objectContaining({
        name: expect.stringContaining('Webhook'),
      })
    );

    await user.click(screen.getByRole('button', { name: /Push 后并行刷缓存/ }));
    expect(onCreateWorkflow).toHaveBeenLastCalledWith(
      expect.objectContaining({
        name: expect.stringContaining('Push'),
      })
    );

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders shimmer skeletons while loading with no workflows and omits false empty state', async () => {
    const { container } = render(
      <WorkflowListSidebar
        workflows={[]}
        activeId=""
        loading={true}
        showTemplates={false}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onToggleTemplates={vi.fn()}
        onSelectWorkflow={vi.fn()}
        onCreateWorkflow={vi.fn()}
      />
    );

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByText('还没有工作流')).not.toBeInTheDocument();
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
