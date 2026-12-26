import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { CleanupStageList, CleanupStepRows } from './CleanupStageList';

describe('CleanupStageList', () => {
  it('renders toggleable and static stages with badges, descriptions, and children', async () => {
    const user = userEvent.setup();
    const onToggleStage1 = vi.fn();

    render(
      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '阶段 1 · 收回共享盘权限',
            description: '仅收回所选 SA 权限',
            badge: 'Drive API',
            checked: true,
            onToggle: onToggleStage1,
            children: <div>Stage 1 controls</div>,
          },
          {
            id: 'stage-2',
            title: '阶段 2 · 静态说明',
            description: '无需勾选的阶段',
            children: <div>Stage 2 content</div>,
          },
        ]}
      />
    );

    const checkbox = screen.getByRole('checkbox', { name: '阶段 1 · 收回共享盘权限' });
    expect(checkbox).toBeChecked();
    expect(screen.getByText('Drive API')).toBeInTheDocument();
    expect(screen.getByText('仅收回所选 SA 权限')).toBeInTheDocument();
    expect(screen.getByText('Stage 1 controls').parentElement).toHaveClass('pl-5');

    expect(screen.getByText('阶段 2 · 静态说明')).toBeInTheDocument();
    expect(screen.getByText('无需勾选的阶段')).toBeInTheDocument();
    expect(screen.getByText('Stage 2 content').parentElement).not.toHaveClass('pl-5');
    expect(screen.getAllByRole('checkbox')).toHaveLength(1);

    await user.click(checkbox);
    expect(onToggleStage1).toHaveBeenCalledTimes(1);
    expect(onToggleStage1).toHaveBeenCalledWith(false);
  });

  it('renders as non-toggleable when checked or onToggle is missing and handles empty stage lists', () => {
    const { rerender, container } = render(
      <CleanupStageList
        stages={[
          {
            id: 'stage-readonly',
            title: '只读阶段',
            checked: true,
          },
          {
            id: 'stage-missing-checked',
            title: '缺少勾选状态',
            onToggle: vi.fn(),
          },
        ]}
      />
    );

    expect(screen.getByText('只读阶段')).toBeInTheDocument();
    expect(screen.getByText('缺少勾选状态')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();

    rerender(<CleanupStageList stages={[]} />);
    expect(container.firstChild).toBeEmptyDOMElement();
  });

  it('supports toggling unchecked stages via keyboard Space and passes axe accessibility checks', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn();

    const { container } = render(
      <CleanupStageList
        stages={[
          {
            id: 'stage-kbd',
            title: '阶段 3 · 删除本地号池',
            description: '勾选后同时移除号池记录',
            badge: '可选',
            checked: false,
            onToggle,
          },
        ]}
      />
    );

    const checkbox = screen.getByRole('checkbox', { name: '阶段 3 · 删除本地号池' });
    expect(checkbox).not.toBeChecked();
    checkbox.focus();
    await user.keyboard(' ');
    expect(onToggle).toHaveBeenCalledWith(true);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});

describe('CleanupStepRows', () => {
  it('returns null when both steps and errors are empty', () => {
    const { container } = render(<CleanupStepRows steps={[]} />);
    expect(container.firstChild).toBeNull();
  });

  it('renders success steps, failed steps, and error summary block with decorative icons hidden from AT', async () => {
    const { container } = render(
      <CleanupStepRows
        steps={[
          { ok: true, message: '已收回 3 条共享盘权限' },
          { ok: false, message: '移出群组成员失败' },
        ]}
        errors={['403 Forbidden: insufficient permissions', '429 Too Many Requests']}
      />
    );

    const okText = screen.getByText('已收回 3 条共享盘权限');
    const failText = screen.getByText('移出群组成员失败');

    expect(okText.parentElement?.className).toContain('text-ink-muted');
    expect(failText.parentElement?.className).toContain('text-ink-danger');
    expect(screen.getByText('403 Forbidden: insufficient permissions')).toBeInTheDocument();
    expect(screen.getByText('429 Too Many Requests')).toBeInTheDocument();

    const icons = container.querySelectorAll('svg');
    expect(icons).toHaveLength(4);
    icons.forEach((svg) => expect(svg).toHaveAttribute('aria-hidden', 'true'));

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders error summary even when steps array is empty', () => {
    render(<CleanupStepRows steps={[]} errors={['网络连接超时']} />);
    expect(screen.getByText('网络连接超时')).toBeInTheDocument();
  });
});
