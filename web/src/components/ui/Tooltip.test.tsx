import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { Modal } from './Modal';
import { Tooltip, TooltipProvider } from './Tooltip';

describe('Tooltip', () => {
  it('opens on focus, closes on Escape, and uses custom label for aria-label', async () => {
    const user = userEvent.setup();
    const { container } = render(
      <TooltipProvider delayDuration={0}>
        <Tooltip text="启用后将自动监听网盘变更" label="实时监听" />
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: '实时监听说明' });
    expect(trigger).toHaveAttribute('type', 'button');

    await user.tab();
    expect(trigger).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent('启用后将自动监听网盘变更');

    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('opens on hover when delayDuration is 0 and closes on pointer down outside', async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider delayDuration={0}>
        <div>
          <Tooltip text="悬停提示说明" />
          <button type="button">外部按钮</button>
        </div>
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: '查看说明' });
    await user.hover(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent('悬停提示说明');

    fireEvent.pointerDown(screen.getByRole('button', { name: '外部按钮' }), {
      button: 0,
      pointerType: 'mouse',
    });
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
  });

  it('toggles open and closed on mouse click and keyboard activation (detail === 0)', async () => {
    const user = userEvent.setup();
    render(<Tooltip text="点击切换说明" label="防抖时间" />);

    const trigger = screen.getByRole('button', { name: '防抖时间说明' });

    // Mouse click opens and pins
    await user.click(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent('点击切换说明');

    // Second mouse click closes
    await user.click(trigger);
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    // Keyboard synthetic click (detail === 0) opens and closes
    fireEvent.click(trigger, { detail: 0 });
    expect(await screen.findByRole('tooltip')).toHaveTextContent('点击切换说明');

    fireEvent.click(trigger, { detail: 0 });
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
  });

  it('dismisses only the open Tooltip on Escape when rendered inside a Modal', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <TooltipProvider delayDuration={0}>
        <Modal open title="包含提示的弹窗" onClose={onClose}>
          <Tooltip text="嵌套弹窗内的字段说明" label="字段" />
        </Modal>
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: '字段说明' });
    await user.click(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent('嵌套弹窗内的字段说明');

    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
    expect(onClose).not.toHaveBeenCalled();

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('cancels pending open timer on Escape under default delayDuration so tooltip does not reopen', () => {
    vi.useFakeTimers();
    try {
      render(<Tooltip text="默认延迟提示" label="延迟" />);
      const trigger = screen.getByRole('button', { name: '延迟说明' });

      fireEvent.pointerMove(trigger, { pointerType: 'mouse' });
      fireEvent.pointerDown(trigger, { pointerType: 'mouse' });
      fireEvent.click(trigger, { detail: 1 });
      expect(screen.getByRole('tooltip')).toHaveTextContent('默认延迟提示');

      fireEvent.keyDown(document, { key: 'Escape' });
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

      act(() => {
        vi.advanceTimersByTime(250);
      });
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });
});
