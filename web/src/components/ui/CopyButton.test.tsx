import { act, fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clipboardWriteTextMock } from '../../test/setup';
import { CopyButton } from './CopyButton';

describe('CopyButton', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders default or custom label, copies text, and resets status after 1200ms', async () => {
    vi.useFakeTimers();
    const { container } = render(<CopyButton text="https://strm.example.com" label="复制链接" />);

    const btn = screen.getByRole('button', { name: '复制链接' });
    expect(btn).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(btn);
    });

    expect(clipboardWriteTextMock).toHaveBeenCalledWith('https://strm.example.com');
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(screen.getByRole('button', { name: '复制链接' })).toBeInTheDocument();

    vi.useRealTimers();
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('shows error feedback when clipboard write fails and resets after 2000ms', async () => {
    vi.useFakeTimers();
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);
    clipboardWriteTextMock.mockRejectedValueOnce(new Error('Clipboard unavailable'));

    render(<CopyButton text="secret" />);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(screen.getByRole('button', { name: '复制失败' })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1999);
    });
    expect(screen.getByRole('button', { name: '复制失败' })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();

    document.execCommand = originalExecCommand;
  });

  it('clears pending reset timer on unmount and copies empty string safely', async () => {
    vi.useFakeTimers();
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');
    const { unmount } = render(<CopyButton text="" />);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(clipboardWriteTextMock).toHaveBeenCalledWith('');
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    clearTimeoutSpy.mockRestore();
  });

  it('announces copy success via persistent role=status and failure via role=alert without shifting focus', async () => {
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);

    render(<CopyButton text="https://strm.example.com" />);

    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveClass('sr-only');
    expect(liveStatus).toHaveTextContent('');

    const btn = screen.getByRole('button', { name: '复制' });
    btn.focus();
    expect(btn).toHaveFocus();

    await act(async () => {
      fireEvent.click(btn);
    });
    expect(screen.getByRole('status')).toHaveTextContent('已复制到剪贴板');
    expect(btn).toHaveFocus();

    clipboardWriteTextMock.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      fireEvent.click(btn);
    });
    const alertRegion = screen.getByRole('alert');
    expect(alertRegion).toHaveTextContent('复制失败，请手动复制');
    expect(screen.getByRole('status')).toBe(liveStatus);
    expect(liveStatus).toHaveTextContent('');
    expect(alertRegion).not.toBe(liveStatus);
    expect(btn).toHaveFocus();

    document.execCommand = originalExecCommand;
  });

  it('ignores stale clipboard resolution when a newer copy request settles first', async () => {
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);

    let rejectFirst!: (reason?: unknown) => void;
    let resolveSecond!: () => void;
    clipboardWriteTextMock
      .mockImplementationOnce(
        () =>
          new Promise<void>((_resolve, reject) => {
            rejectFirst = reject;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveSecond = resolve;
          })
      );

    render(<CopyButton text="https://strm.example.com" />);
    const btn = screen.getByRole('button', { name: '复制' });

    fireEvent.click(btn);
    fireEvent.click(btn);

    await act(async () => {
      resolveSecond();
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    await act(async () => {
      rejectFirst(new Error('stale failure'));
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    document.execCommand = originalExecCommand;
  });
});
