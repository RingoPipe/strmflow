import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ToastMsg } from '../../stores/toastStore';

const toastActions = vi.hoisted(() => ({
  dismissToast: vi.fn(),
  pauseToast: vi.fn(),
  resumeToast: vi.fn(),
}));

vi.mock('../../stores/toastStore', () => ({
  dismissToast: toastActions.dismissToast,
  pauseToast: toastActions.pauseToast,
  resumeToast: toastActions.resumeToast,
}));

import { ToastItem } from './ToastItem';

function makeToast(overrides: Partial<ToastMsg> = {}): ToastMsg {
  return {
    id: 1,
    type: 'info',
    text: '同步任务已启动',
    durationMs: 4000,
    remainingMs: 4000,
    segmentDurationMs: 4000,
    progressFrom: 1,
    timerRunId: 1,
    paused: false,
    persistent: false,
    closing: false,
    repeatCount: 1,
    ...overrides,
  };
}

describe('ToastItem', () => {
  beforeEach(() => {
    toastActions.dismissToast.mockClear();
    toastActions.pauseToast.mockClear();
    toastActions.resumeToast.mockClear();
  });

  it('renders info, success, and error variants with repeat badge and dismiss callback', async () => {
    const user = userEvent.setup();
    const { rerender } = render(<ToastItem toast={makeToast({ type: 'info' })} />);

    expect(screen.getByText('同步任务已启动')).toBeInTheDocument();
    expect(screen.queryByTestId('toast-repeat-badge')).not.toBeInTheDocument();
    expect(screen.getByTestId('toast-countdown-track')).toBeInTheDocument();

    rerender(<ToastItem toast={makeToast({ type: 'success', text: '保存成功' })} />);
    expect(screen.getByText('保存成功')).toBeInTheDocument();

    rerender(
      <ToastItem
        toast={makeToast({
          id: 2,
          type: 'error',
          text: '请求失败',
          repeatCount: 3,
          paused: true,
        })}
      />
    );
    const repeatBadge = screen.getByTestId('toast-repeat-badge');
    expect(repeatBadge).toHaveTextContent('×3');
    expect(repeatBadge).toHaveAttribute('aria-label', '重复 3 次');
    expect(screen.getByText('已暂停')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '关闭通知' }));
    expect(toastActions.dismissToast).toHaveBeenCalledWith(2);
  });

  it('coordinates hover and keyboard focus pause/resume without resuming prematurely', () => {
    const { container } = render(<ToastItem toast={makeToast({ id: 3 })} />);
    const root = container.firstElementChild as HTMLElement;
    const closeBtn = screen.getByRole('button', { name: '关闭通知' });

    fireEvent.mouseEnter(root);
    expect(toastActions.pauseToast).toHaveBeenCalledTimes(1);
    expect(toastActions.pauseToast).toHaveBeenLastCalledWith(3);

    fireEvent.focus(closeBtn);
    expect(toastActions.pauseToast).toHaveBeenCalledTimes(2);

    // Leaving mouse while focus remains inside keeps toast paused.
    fireEvent.mouseLeave(root);
    expect(toastActions.resumeToast).not.toHaveBeenCalled();

    // Focus moving between children inside the toast does not resume.
    fireEvent.blur(closeBtn, { relatedTarget: root });
    expect(toastActions.resumeToast).not.toHaveBeenCalled();

    // Focus moving outside resumes when no longer hovered.
    fireEvent.blur(closeBtn, { relatedTarget: document.body });
    expect(toastActions.resumeToast).toHaveBeenCalledTimes(1);
    expect(toastActions.resumeToast).toHaveBeenLastCalledWith(3);

    // Focus then hover, blur outside keeps paused until mouse leaves.
    fireEvent.focus(closeBtn);
    fireEvent.mouseEnter(root);
    fireEvent.blur(closeBtn, { relatedTarget: document.body });
    expect(toastActions.resumeToast).toHaveBeenCalledTimes(1);

    fireEvent.mouseLeave(root);
    expect(toastActions.resumeToast).toHaveBeenCalledTimes(2);
  });

  it('hides countdown bar and paused badge for persistent or closing toasts', () => {
    const { container, rerender } = render(
      <ToastItem toast={makeToast({ persistent: true, paused: true })} />
    );

    const root = container.firstElementChild as HTMLElement;
    expect(root).toHaveAttribute('data-toast-persistent', 'true');
    expect(root).toHaveAttribute('data-toast-paused', 'true');
    expect(screen.queryByTestId('toast-countdown-track')).not.toBeInTheDocument();
    expect(screen.queryByText('已暂停')).not.toBeInTheDocument();

    rerender(<ToastItem toast={makeToast({ persistent: false, paused: true, closing: true })} />);
    expect(root).toHaveClass('animate-toast-out');
    expect(screen.queryByText('已暂停')).not.toBeInTheDocument();

    // Closing toasts ignore hover/focus pause/resume and Escape dismissal.
    fireEvent.mouseEnter(root);
    fireEvent.mouseLeave(root);
    fireEvent.focus(screen.getByRole('button', { name: '关闭通知' }));
    fireEvent.blur(screen.getByRole('button', { name: '关闭通知' }), {
      relatedTarget: document.body,
    });
    fireEvent.keyDown(root, { key: 'Escape' });
    expect(toastActions.pauseToast).not.toHaveBeenCalled();
    expect(toastActions.resumeToast).not.toHaveBeenCalled();
    expect(toastActions.dismissToast).not.toHaveBeenCalled();
  });

  it('dismisses an active toast when Escape is pressed', () => {
    const { container } = render(<ToastItem toast={makeToast({ id: 9 })} />);
    const root = container.firstElementChild as HTMLElement;

    fireEvent.keyDown(root, { key: 'Escape' });
    expect(toastActions.dismissToast).toHaveBeenCalledWith(9);
  });
});
