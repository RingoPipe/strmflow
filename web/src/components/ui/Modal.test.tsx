import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { Modal } from './Modal';

describe('Modal', () => {
  it('renders ARIA dialog semantics, heading title, body, footer, and passes axe checks', async () => {
    const onClose = vi.fn();

    render(
      <Modal
        open
        title="编辑同步配置"
        widthCls="max-w-lg"
        closeLabel="关闭配置弹窗"
        onClose={onClose}
        footer={<button type="button">保存配置</button>}
      >
        <p>弹窗正文内容</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '编辑同步配置' });
    expect(dialog).toBeInTheDocument();
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveClass('max-w-lg');
    expect(screen.getByRole('heading', { level: 3, name: '编辑同步配置' })).toBeInTheDocument();
    expect(screen.getByText('弹窗正文内容')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保存配置' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭配置弹窗' })).toBeInTheDocument();

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('does not render dialog content when open is false', () => {
    render(
      <Modal open={false} title="隐藏弹窗" onClose={vi.fn()}>
        <p>不可见内容</p>
      </Modal>
    );

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByText('不可见内容')).not.toBeInTheDocument();
  });

  it('invokes onClose when clicking the close button or pressing Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <Modal open title="快捷键测试" onClose={onClose}>
        <button type="button">内部按钮</button>
      </Modal>
    );

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('invokes onClose on backdrop pointer-down outside, but ignores clicks inside tooltips or poppers', async () => {
    const onClose = vi.fn();

    render(
      <div>
        <div data-testid="outside-area">外部区域</div>
        <div role="tooltip" data-testid="floating-tooltip">
          提示文本
        </div>
        <div data-radix-popper-content-wrapper="" data-testid="popper-wrapper">
          <span>弹出菜单</span>
        </div>
        <Modal open title="遮罩测试" onClose={onClose}>
          <p>内容</p>
        </Modal>
      </div>
    );

    // Allow Radix DismissableLayer's setTimeout(..., 0) pointerdown listener to attach
    await new Promise((resolve) => setTimeout(resolve, 0));

    // Pointer down inside tooltip should not close modal
    fireEvent.pointerDown(screen.getByTestId('floating-tooltip'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).not.toHaveBeenCalled();

    // Pointer down inside Radix popper wrapper should not close modal
    fireEvent.pointerDown(screen.getByText('弹出菜单'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).not.toHaveBeenCalled();

    // Pointer down on backdrop / outside element should close modal
    fireEvent.pointerDown(screen.getByTestId('outside-area'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
