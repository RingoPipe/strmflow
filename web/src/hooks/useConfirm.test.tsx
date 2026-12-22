import { useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../components/ui/ConfirmDialog';
import { useConfirm, type ConfirmOptions } from '../components/ui/confirmContext';

function ConfirmHarness({
  options,
  onResult,
}: {
  options: ConfirmOptions | string;
  onResult: (val: boolean) => void;
}) {
  const confirm = useConfirm();
  const [lastResult, setLastResult] = useState<string>('idle');

  return (
    <div>
      <button
        type="button"
        onClick={async () => {
          const ok = await confirm(options);
          setLastResult(String(ok));
          onResult(ok);
        }}
      >
        触发确认
      </button>
      <span data-testid="result">{lastResult}</span>
    </div>
  );
}

describe('useConfirm', () => {
  it('throws an error when used outside ConfirmProvider', () => {
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    function BrokenComponent() {
      useConfirm();
      return null;
    }

    expect(() => render(<BrokenComponent />)).toThrow(
      'useConfirm must be used within a ConfirmProvider'
    );
    spy.mockRestore();
  });

  it('opens dialog with string shorthand and resolves true on confirm', async () => {
    const user = userEvent.setup();
    const onResult = vi.fn();

    render(
      <ConfirmProvider>
        <ConfirmHarness options="确认继续执行该操作吗？" onResult={onResult} />
      </ConfirmProvider>
    );

    const trigger = screen.getByRole('button', { name: '触发确认' });
    await user.click(trigger);

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('确认操作')).toBeInTheDocument();
    expect(screen.getByText('确认继续执行该操作吗？')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '确认' }));

    await waitFor(() => {
      expect(onResult).toHaveBeenCalledWith(true);
    });
    expect(screen.getByTestId('result')).toHaveTextContent('true');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('supports custom ConfirmOptions and resolves false on cancel, close button, and Escape', async () => {
    const user = userEvent.setup();
    const onResult = vi.fn();

    render(
      <ConfirmProvider>
        <ConfirmHarness
          options={{
            title: '移除共享盘',
            message: '移除后不会删除云端文件。',
            confirmLabel: '确认移除',
            cancelLabel: '暂不移除',
            danger: false,
          }}
          onResult={onResult}
        />
      </ConfirmProvider>
    );

    const trigger = screen.getByRole('button', { name: '触发确认' });

    // Cancel via cancel button
    await user.click(trigger);
    expect(screen.getByRole('heading', { name: '移除共享盘' })).toBeInTheDocument();
    expect(screen.getByText('移除后不会删除云端文件。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '确认移除' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '暂不移除' }));
    await waitFor(() => expect(onResult).toHaveBeenLastCalledWith(false));

    // Cancel via close X button
    await user.click(trigger);
    await user.click(screen.getByRole('button', { name: '关闭确认弹窗' }));
    await waitFor(() => expect(onResult).toHaveBeenCalledTimes(2));
    expect(onResult).toHaveBeenLastCalledWith(false);

    // Cancel via Escape key
    await user.click(trigger);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(onResult).toHaveBeenCalledTimes(3));
    expect(onResult).toHaveBeenLastCalledWith(false);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('resolves previous pending confirmation with false when superseded or unmounted', async () => {
    const user = userEvent.setup();
    const results: string[] = [];

    function MultiConfirmHarness() {
      const confirm = useConfirm();
      return (
        <div>
          <button
            type="button"
            onClick={() => {
              void confirm('第一个确认').then((v) => results.push(`first:${v}`));
              void confirm('第二个确认').then((v) => results.push(`second:${v}`));
            }}
          >
            连续触发
          </button>
        </div>
      );
    }

    const { unmount } = render(
      <ConfirmProvider>
        <MultiConfirmHarness />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '连续触发' }));
    expect(screen.getByText('第二个确认')).toBeInTheDocument();
    await waitFor(() => expect(results).toEqual(['first:false']));

    unmount();
    await waitFor(() => expect(results).toEqual(['first:false', 'second:false']));
  });
});
