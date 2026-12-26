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

  it('wires aria-describedby to stage descriptions, uses ordered list semantics, and enforces 44px mobile touch targets', async () => {
    const { container } = render(
      <CleanupStageList
        stages={[
          {
            id: 'stage-a11y',
            title: '阶段 1 · 收回权限',
            description: '仅撤销当前号池关联的 SA 权限',
            checked: true,
            onToggle: vi.fn(),
          },
        ]}
      />
    );

    const list = screen.getByRole('list');
    expect(list.tagName).toBe('OL');
    expect(screen.getAllByRole('listitem')).toHaveLength(1);

    const checkbox = screen.getByRole('checkbox', { name: '阶段 1 · 收回权限' });
    expect(checkbox).toHaveAccessibleDescription('仅撤销当前号池关联的 SA 权限');

    const label = checkbox.closest('label');
    expect(label).toHaveClass('min-h-[44px]', 'lg:min-h-6');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('prevents toggling disabled stages via pointer or keyboard and passes axe', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn();

    const { container } = render(
      <CleanupStageList
        stages={[
          {
            id: 'stage-disabled',
            title: '阶段 4 · 删除云端 SA',
            description: '当前处于只读模式',
            checked: false,
            disabled: true,
            onToggle,
          },
        ]}
      />
    );

    const checkbox = screen.getByRole('checkbox', { name: '阶段 4 · 删除云端 SA' });
    expect(checkbox).toBeDisabled();
    await user.click(checkbox);
    checkbox.focus();
    await user.keyboard(' ');
    expect(onToggle).not.toHaveBeenCalled();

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
    expect(okText.parentElement).toHaveTextContent('成功：已收回 3 条共享盘权限');
    expect(failText.parentElement).toHaveTextContent('失败：移出群组成员失败');

    const alertRegion = screen.getByRole('alert');
    expect(alertRegion).toHaveTextContent('403 Forbidden: insufficient permissions');
    expect(alertRegion).toHaveTextContent('429 Too Many Requests');

    const icons = container.querySelectorAll('svg');
    expect(icons).toHaveLength(4);
    icons.forEach((svg) => expect(svg).toHaveAttribute('aria-hidden', 'true'));

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders error summary as role=alert even when steps array is empty', () => {
    render(<CleanupStepRows steps={[]} errors={['网络连接超时']} />);
    const alertRegion = screen.getByRole('alert');
    expect(alertRegion).toHaveTextContent('网络连接超时');
  });

  it('omits role=alert when only steps are present without errors', () => {
    render(<CleanupStepRows steps={[{ ok: true, message: '已清理 2 个本地 SA' }]} />);
    expect(screen.getByText('已清理 2 个本地 SA')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
