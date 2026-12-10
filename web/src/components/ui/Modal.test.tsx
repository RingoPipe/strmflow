import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { LazyModalPresence } from './LazyModalPresence';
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

  it('binds Radix enter and exit motion classes on overlay and dialog content', () => {
    render(
      <Modal open title="动效测试" onClose={vi.fn()}>
        <p>正文</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '动效测试' });
    expect(dialog).toHaveAttribute('data-state', 'open');
    expect(dialog).toHaveClass(
      'data-[state=open]:animate-modal-content-in',
      'data-[state=closed]:animate-modal-content-out'
    );

    const overlay = dialog.parentElement;
    expect(overlay).toHaveAttribute('data-state', 'open');
    expect(overlay).toHaveClass(
      'data-[state=open]:animate-modal-overlay-in',
      'data-[state=closed]:animate-modal-overlay-out'
    );
  });
});

describe('LazyModalPresence', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('defers mounting until opened, holds mounted during exit, then unmounts and resets local state on reopen', () => {
    vi.useFakeTimers();
    const onMount = vi.fn();

    function StatefulModalChild({
      open,
      label,
      onClose,
    }: {
      open: boolean;
      label: string;
      onClose: () => void;
    }) {
      const [draft, setDraft] = useState('initial');
      return (
        <div data-testid="modal-shell" data-open={String(open)} data-label={label}>
          <Modal open={open} title={`弹窗 · ${label}`} onClose={onClose}>
            <input aria-label="草稿输入" value={draft} onChange={(e) => setDraft(e.target.value)} />
          </Modal>
        </div>
      );
    }

    function Harness({ item }: { item: { name: string } | null }) {
      return (
        <LazyModalPresence data={item}>
          {(activeItem, open) => {
            onMount(activeItem.name, open);
            return <StatefulModalChild open={open} label={activeItem.name} onClose={vi.fn()} />;
          }}
        </LazyModalPresence>
      );
    }

    const { rerender } = render(<Harness item={null} />);
    expect(onMount).not.toHaveBeenCalled();
    expect(screen.queryByTestId('modal-shell')).not.toBeInTheDocument();

    rerender(<Harness item={{ name: '媒体库A' }} />);
    expect(screen.getByRole('dialog', { name: '弹窗 · 媒体库A' })).toBeInTheDocument();
    const input = screen.getByLabelText('草稿输入');
    fireEvent.change(input, { target: { value: 'edited' } });
    expect(input).toHaveValue('edited');

    // Close modal: payload remains frozen and shell stays mounted for 150ms exit
    rerender(<Harness item={null} />);
    const exitingShell = screen.getByTestId('modal-shell');
    expect(exitingShell).toHaveAttribute('data-open', 'false');
    expect(exitingShell).toHaveAttribute('data-label', '媒体库A');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(screen.queryByTestId('modal-shell')).not.toBeInTheDocument();

    // Reopen modal: local state resets cleanly
    rerender(<Harness item={{ name: '媒体库B' }} />);
    expect(screen.getByRole('dialog', { name: '弹窗 · 媒体库B' })).toBeInTheDocument();
    expect(screen.getByLabelText('草稿输入')).toHaveValue('initial');
  });
});
