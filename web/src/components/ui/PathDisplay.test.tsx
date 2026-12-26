import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { Modal } from './Modal';
import { PathDisplay } from './PathDisplay';
import { TooltipProvider } from './Tooltip';

const LONG_CJK_PATH =
  '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p HEVC-10bit]/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';

describe('PathDisplay', () => {
  it('renders short strings without middle split and returns null when empty', () => {
    const { container, rerender } = render(<PathDisplay value="" />);
    expect(container.firstChild).toBeNull();

    rerender(<PathDisplay value="FilmA.mkv" />);
    const trigger = screen.getByRole('button', { name: 'FilmA.mkv' });
    expect(trigger).toHaveTextContent('FilmA.mkv');
    expect(trigger.querySelector('[data-path-head]')).toBeNull();
    expect(trigger.querySelector('[data-path-tail]')).toBeNull();
    expect(trigger.className).toContain('min-h-[44px]');
    expect(trigger.className).toContain('min-w-[44px]');
    expect(trigger.className).toContain('overflow-hidden');
    expect(trigger.className).not.toContain('-my-2.5');
  });

  it('splits long CJK paths into head and preserved episode/extension tail and passes axe', async () => {
    const { container } = render(
      <TooltipProvider delayDuration={0}>
        <PathDisplay value={LONG_CJK_PATH} />
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: LONG_CJK_PATH });
    const head = trigger.querySelector('[data-path-head]');
    const tail = trigger.querySelector('[data-path-tail]');

    expect(head).not.toBeNull();
    expect(tail).not.toBeNull();
    expect(tail?.textContent).toContain('S01E27');
    expect(tail?.textContent?.endsWith('.strm')).toBe(true);
    expect(tail?.className).toContain('max-w-[65%]');
    expect(tail?.className).toContain('whitespace-pre');
    expect(`${head?.textContent}${tail?.textContent}`).toBe(LONG_CJK_PATH);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('opens on keyboard focus, dismisses on Escape, and opens on hover', async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider delayDuration={0}>
        <div>
          <PathDisplay value={LONG_CJK_PATH} />
          <button type="button">外部元素</button>
        </div>
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: LONG_CJK_PATH });
    await user.tab();
    expect(trigger).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    await user.hover(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

    fireEvent.pointerDown(screen.getByRole('button', { name: '外部元素' }), {
      button: 0,
      pointerType: 'mouse',
    });
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
  });

  it('pins and unpins on tap/click and supports stopPropagation and keyboard activation', async () => {
    const user = userEvent.setup();
    const onParentClick = vi.fn();
    const onParentPointerDown = vi.fn();

    render(
      <div onClick={onParentClick} onPointerDown={onParentPointerDown}>
        <PathDisplay value={LONG_CJK_PATH} prefix="→ " stopPropagation />
      </div>
    );

    const trigger = screen.getByRole('button', { name: LONG_CJK_PATH });

    await user.click(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);
    expect(onParentClick).not.toHaveBeenCalled();
    expect(onParentPointerDown).not.toHaveBeenCalled();

    await user.click(trigger);
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    fireEvent.click(trigger, { detail: 0 });
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

    fireEvent.click(trigger, { detail: 0 });
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
  });

  it('respects pinOnClick={false} for mouse clicks while still pinning on touch and stopping double-click when stopPropagation is set', async () => {
    const user = userEvent.setup();
    const onDoubleClick = vi.fn();

    render(
      <div onDoubleClick={onDoubleClick}>
        <PathDisplay value={LONG_CJK_PATH} pinOnClick={false} />
        <PathDisplay value="Secondary.strm" stopPropagation />
      </div>
    );

    const noPinTrigger = screen.getByRole('button', { name: LONG_CJK_PATH });
    fireEvent.pointerDown(noPinTrigger, { pointerType: 'mouse' });
    await user.click(noPinTrigger);
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

    fireEvent.touchStart(noPinTrigger);
    fireEvent.click(noPinTrigger, { detail: 1 });
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

    const stopPropTrigger = screen.getByRole('button', { name: 'Secondary.strm' });
    fireEvent.doubleClick(stopPropTrigger);
    expect(onDoubleClick).not.toHaveBeenCalled();
  });

  it('dismisses only the open PathDisplay tooltip on Escape when rendered inside a Modal', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <TooltipProvider delayDuration={0}>
        <Modal open title="路径详情弹窗" onClose={onClose}>
          <PathDisplay value={LONG_CJK_PATH} />
        </Modal>
      </TooltipProvider>
    );

    const trigger = screen.getByRole('button', { name: LONG_CJK_PATH });
    await user.click(trigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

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
      render(<PathDisplay value={LONG_CJK_PATH} />);
      const trigger = screen.getByRole('button', { name: LONG_CJK_PATH });

      fireEvent.pointerMove(trigger, { pointerType: 'mouse' });
      fireEvent.pointerDown(trigger, { pointerType: 'mouse' });
      fireEvent.click(trigger, { detail: 1 });
      expect(screen.getByRole('tooltip')).toHaveTextContent(LONG_CJK_PATH);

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
