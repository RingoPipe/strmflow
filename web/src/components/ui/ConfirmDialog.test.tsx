import { useState } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { runSessionResetHandlers } from '../../stores/sessionResetRegistry';
import { ConfirmDialog as ConfirmModal, ConfirmProvider } from '../ui/ConfirmDialog';
import { useConfirm } from './confirmContext';

function ConfirmHarness({ options }: { options: Parameters<ReturnType<typeof useConfirm>>[0] }) {
  const confirm = useConfirm();
  const [result, setResult] = useState<string>('idle');

  return (
    <div>
      <button
        type="button"
        onClick={() => {
          void confirm(options).then((ok) => setResult(ok ? 'confirmed' : 'cancelled'));
        }}
      >
        触发确认
      </button>
      <span data-testid="confirm-result">{result}</span>
    </div>
  );
}

describe('ConfirmModal and useConfirm', () => {
  it('renders ConfirmModal with custom labels and invokes onConfirm / onCancel', async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    render(
      <ConfirmModal
        open
        title="删除任务"
        message="确认删除该同步任务？"
        confirmLabel="永久删除"
        cancelLabel="保留"
        danger
        onConfirm={onConfirm}
        onCancel={onCancel}
      />
    );

    expect(screen.getByRole('heading', { level: 2, name: '删除任务' })).toBeInTheDocument();
    expect(screen.getByText('确认删除该同步任务？')).toBeInTheDocument();

    const dialog = screen.getByRole('dialog', { name: '删除任务' });
    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(axeResults.violations).toEqual([]);

    const confirmBtn = screen.getByRole('button', { name: '永久删除' });
    expect(confirmBtn).toHaveClass('bg-surface-danger-solid');
    expect(confirmBtn.className).not.toMatch(/\bshadow-/);

    await user.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '保留' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('resolves true on confirm and false on cancel/Escape via ConfirmProvider + hooks/useConfirm', async () => {
    const user = userEvent.setup();

    render(
      <ConfirmProvider>
        <ConfirmHarness
          options={{
            title: '清空缓存',
            message: '确认清空所有缓存条目？',
            confirmLabel: '确认清空',
            cancelLabel: '取消',
            danger: false,
          }}
        />
      </ConfirmProvider>
    );

    const trigger = screen.getByRole('button', { name: '触发确认' });
    await user.click(trigger);

    expect(await screen.findByRole('heading', { name: '清空缓存' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认清空' }));
    await waitFor(() => {
      expect(screen.getByTestId('confirm-result')).toHaveTextContent('confirmed');
    });
    expect(trigger).toHaveFocus();

    // Open again and cancel via Escape
    await user.click(trigger);
    expect(await screen.findByRole('heading', { name: '清空缓存' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.getByTestId('confirm-result')).toHaveTextContent('cancelled');
    });
  });

  it('supports string shorthand message in useConfirm', async () => {
    const user = userEvent.setup();
    render(
      <ConfirmProvider>
        <ConfirmHarness options="确认继续此操作？" />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '触发确认' }));
    expect(await screen.findByText('确认继续此操作？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await waitFor(() => {
      expect(screen.getByTestId('confirm-result')).toHaveTextContent('cancelled');
    });
  });

  it('throws a clear error when useConfirm is called outside ConfirmProvider', () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => render(<ConfirmHarness options="test" />)).toThrow(
      'useConfirm must be used within a ConfirmProvider'
    );
    errorSpy.mockRestore();
  });

  it('dismisses an open dialog and resolves false when session reset handlers run', async () => {
    const user = userEvent.setup();
    render(
      <ConfirmProvider>
        <ConfirmHarness
          options={{
            title: '高危删除确认',
            message: '确认删除该媒体库？',
          }}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '触发确认' }));
    expect(await screen.findByRole('heading', { name: '高危删除确认' })).toBeInTheDocument();

    act(() => {
      runSessionResetHandlers();
    });

    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: '高危删除确认' })).not.toBeInTheDocument();
      expect(screen.getByTestId('confirm-result')).toHaveTextContent('cancelled');
    });
  });

  it('supports optional headingLevel override on ConfirmModal', async () => {
    render(
      <ConfirmModal
        open
        title="嵌套确认"
        headingLevel="h3"
        message="确认执行该嵌套操作？"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />
    );

    expect(screen.getByRole('heading', { level: 3, name: '嵌套确认' })).toBeInTheDocument();
    const dialog = screen.getByRole('dialog', { name: '嵌套确认' });
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(results.violations).toEqual([]);
  });

  it('settles superseded confirm calls with false and preserves original trigger focus restoration', async () => {
    const user = userEvent.setup();
    const outcomes: string[] = [];

    function OverlappingHarness() {
      const confirm = useConfirm();
      return (
        <button
          type="button"
          onClick={() => {
            void confirm({ title: '第一次确认', message: '首次提示' }).then((ok) =>
              outcomes.push(`first:${String(ok)}`)
            );
            void confirm({ title: '第二次确认', message: '覆盖提示' }).then((ok) =>
              outcomes.push(`second:${String(ok)}`)
            );
          }}
        >
          连续触发
        </button>
      );
    }

    render(
      <ConfirmProvider>
        <OverlappingHarness />
      </ConfirmProvider>
    );

    const trigger = screen.getByRole('button', { name: '连续触发' });
    await user.click(trigger);

    expect(await screen.findByRole('heading', { name: '第二次确认' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认' }));

    await waitFor(() => {
      expect(outcomes).toEqual(['first:false', 'second:true']);
    });
    expect(trigger).toHaveFocus();
  });

  it('resolves pending confirm promise with false when ConfirmProvider unmounts', async () => {
    const user = userEvent.setup();
    const settled = vi.fn();

    function UnmountHarness() {
      const confirm = useConfirm();
      return (
        <button
          type="button"
          onClick={() => {
            void confirm({ title: '卸载测试', message: '确认？' }).then(settled);
          }}
        >
          打开确认
        </button>
      );
    }

    const { unmount } = render(
      <ConfirmProvider>
        <UnmountHarness />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '打开确认' }));
    expect(await screen.findByRole('heading', { name: '卸载测试' })).toBeInTheDocument();

    unmount();
    await waitFor(() => {
      expect(settled).toHaveBeenCalledWith(false);
    });
  });
});
