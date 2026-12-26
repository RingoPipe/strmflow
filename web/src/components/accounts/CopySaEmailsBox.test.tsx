import { act, fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clipboardWriteTextMock } from '../../test/setup';
import { getToasts } from '../../stores/toastStore';
import { CopySaEmailsBox } from './CopySaEmailsBox';

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('CopySaEmailsBox', () => {
  it('renders empty state when no emails are provided', () => {
    render(<CopySaEmailsBox emails={[]} />);
    expect(screen.getByText('暂无可复制的 Service Account 邮箱。')).toBeInTheDocument();
  });

  it('splits emails into batches of 10, renders optional group email, and resets copy state after timeout', async () => {
    vi.useFakeTimers();
    const emails = Array.from({ length: 12 }, (_, i) => `sa-${i + 1}@proj.iam.gserviceaccount.com`);

    const { unmount } = render(
      <CopySaEmailsBox emails={emails} groupEmail="sa-group@googlegroups.com" />
    );

    expect(screen.getByText('第 1 批（#1～#10，共 10 个）')).toBeInTheDocument();
    expect(screen.getByText('第 2 批（#11～#12，共 2 个）')).toBeInTheDocument();
    expect(screen.getByText('sa-group@googlegroups.com')).toBeInTheDocument();

    const groupsLink = screen.getByRole('link', { name: /打开 Google Groups/ });
    expect(groupsLink).toHaveAttribute('href', 'https://groups.google.com');

    // Copy all emails
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /复制全部 \(12\)/ }));
      await Promise.resolve();
    });
    expect(clipboardWriteTextMock).toHaveBeenCalledWith(emails.join(', '));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 全部 12 个邮箱' })
    );

    // Copy group email
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /复制群组邮箱/ }));
      await Promise.resolve();
    });
    expect(clipboardWriteTextMock).toHaveBeenCalledWith('sa-group@googlegroups.com');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 群组邮箱' })
    );

    // Copy first batch and verify copied label resets after 1800ms
    const batchButtons = screen.getAllByRole('button', { name: /一键复制本批/ });
    await act(async () => {
      fireEvent.click(batchButtons[0]);
      await Promise.resolve();
    });
    expect(clipboardWriteTextMock).toHaveBeenCalledWith(emails.slice(0, 10).join(', '));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 第 1 批 (10 个)' })
    );
    expect(screen.getByRole('button', { name: /已复制/ })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1800);
    });
    expect(screen.queryByRole('button', { name: /已复制/ })).not.toBeInTheDocument();

    // Selecting textarea on focus
    const textareas = screen.getAllByRole('textbox') as HTMLTextAreaElement[];
    const selectSpy = vi.spyOn(textareas[0], 'select');
    fireEvent.focus(textareas[0]);
    expect(selectSpy).toHaveBeenCalledTimes(1);

    // Unmount while timer active does not throw
    await act(async () => {
      fireEvent.click(screen.getAllByRole('button', { name: /一键复制本批/ })[1]);
      await Promise.resolve();
    });
    unmount();
    act(() => {
      vi.advanceTimersByTime(2000);
    });
  });

  it('notifies error when both async clipboard and execCommand fallback fail', async () => {
    clipboardWriteTextMock.mockRejectedValueOnce(new Error('Permission denied'));
    const origExecCommand = document.execCommand;
    document.execCommand = vi.fn(() => false);

    try {
      render(<CopySaEmailsBox emails={['sa-1@proj.iam.gserviceaccount.com']} />);

      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: /复制全部 \(1\)/ }));
        await Promise.resolve();
      });

      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: '浏览器剪贴板写入失败，请手动选中文本框复制',
        })
      );
    } finally {
      document.execCommand = origExecCommand;
    }
  });

  it('ignores clipboard resolution after unmount and passes axe-core', async () => {
    let resolveWrite!: () => void;
    clipboardWriteTextMock.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          resolveWrite = resolve;
        })
    );

    const { container, unmount } = render(
      <CopySaEmailsBox
        emails={['sa-1@proj.iam.gserviceaccount.com', 'sa-2@proj.iam.gserviceaccount.com']}
        groupEmail="pool@googlegroups.com"
      />
    );

    expect(
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations
    ).toEqual([]);

    fireEvent.click(screen.getByRole('button', { name: /复制全部 \(2\)/ }));
    unmount();
    await act(async () => {
      resolveWrite();
      await Promise.resolve();
    });

    expect(getToasts()).toHaveLength(0);
  });

  it('ignores stale out-of-order clipboard resolutions when a newer copy completes first', async () => {
    let resolveFirst!: () => void;
    let resolveSecond!: () => void;
    clipboardWriteTextMock
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveFirst = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveSecond = resolve;
          })
      );

    render(
      <CopySaEmailsBox
        emails={['sa-1@proj.iam.gserviceaccount.com', 'sa-2@proj.iam.gserviceaccount.com']}
        groupEmail="pool@googlegroups.com"
      />
    );

    fireEvent.click(screen.getByRole('button', { name: /复制全部 \(2\)/ }));
    fireEvent.click(screen.getByRole('button', { name: /复制群组邮箱/ }));

    await act(async () => {
      resolveSecond();
      await Promise.resolve();
    });
    expect(getToasts()).toEqual([
      expect.objectContaining({ type: 'success', text: '已复制 群组邮箱' }),
    ]);

    await act(async () => {
      resolveFirst();
      await Promise.resolve();
    });
    expect(getToasts()).toHaveLength(1);
  });
});
