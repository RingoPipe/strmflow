import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { floatingDockScrollCls, stickyActionScrollCls, stickyHeaderScrollCls } from '../ui/styles';
import { UnsavedChangesBar } from './UnsavedChangesBar';

describe('UnsavedChangesBar', () => {
  afterEach(() => {
    vi.useRealTimers();
  });
  it('renders nothing when dirty is false', () => {
    const { container } = render(
      <UnsavedChangesBar dirty={false} onDiscard={vi.fn()} onSave={vi.fn()} />
    );
    expect(container).toBeEmptyDOMElement();
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();
  });

  it('renders region landmark with default labels, invokes onDiscard and onSave, and passes axe', async () => {
    const user = userEvent.setup();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { container } = render(<UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />);

    const region = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(region).toBeInTheDocument();
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('当前页面有未保存的修改');
    expect(region).toHaveAttribute('aria-describedby', status.id);
    expect(region).not.toHaveAttribute('aria-busy');
    expect(screen.getByText('当前页面有未保存的修改')).toHaveAttribute(
      'title',
      '当前页面有未保存的修改'
    );

    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onDiscard).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '保存当前设置' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports custom labels and disables actions while saving', async () => {
    const user = userEvent.setup();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { rerender } = render(
      <UnsavedChangesBar
        dirty
        message="存储配置已变更"
        discardLabel="重置"
        saveLabel="应用更改"
        onDiscard={onDiscard}
        onSave={onSave}
      />
    );

    expect(screen.getByText('存储配置已变更')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重置' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '应用更改' })).toBeEnabled();

    rerender(
      <UnsavedChangesBar
        dirty
        saving
        message="存储配置已变更"
        discardLabel="重置"
        saveLabel="应用更改"
        onDiscard={onDiscard}
        onSave={onSave}
      />
    );

    const discardBtn = screen.getByRole('button', { name: '重置' });
    const saveBtn = screen.getByRole('button', { name: '保存中...' });
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toHaveAttribute(
      'aria-busy',
      'true'
    );
    expect(saveBtn).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('status')).toHaveTextContent('存储配置已变更，正在保存中');
    expect(discardBtn).toBeDisabled();
    expect(saveBtn).toBeDisabled();

    await user.click(discardBtn);
    await user.click(saveBtn);
    expect(onDiscard).not.toHaveBeenCalled();
    expect(onSave).not.toHaveBeenCalled();
  });

  it('exports shared sticky scroll-padding classes and renders sticky bottom bar inside scroll-pb-unsaved-bar container without axe violations', async () => {
    expect(stickyHeaderScrollCls).toContain('scroll-pt-');
    expect(stickyActionScrollCls).toContain('overflow-x-auto');
    expect(stickyActionScrollCls).toContain('md:scroll-pr-');
    expect(floatingDockScrollCls).toContain('scroll-pb-floating-dock');

    const { container } = render(
      <main id="main-content" className="overflow-y-auto scroll-pb-unsaved-bar">
        <input aria-label="示例配置项" defaultValue="value" />
        <UnsavedChangesBar dirty onDiscard={vi.fn()} onSave={vi.fn()} />
      </main>
    );

    expect(container.querySelector('main#main-content')).toHaveClass('scroll-pb-unsaved-bar');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toHaveClass(
      'sticky',
      'bottom-0'
    );

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('transitions through data-state open and closed, disables clicks while exiting, and unmounts on animationEnd or fallback timer', () => {
    vi.useFakeTimers();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { container, rerender } = render(
      <UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />
    );

    const openRegion = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(openRegion).toHaveAttribute('data-state', 'open');
    expect(openRegion.className).toContain('data-[state=open]:animate-bar-in');
    expect(openRegion.className).toContain('data-[state=closed]:animate-bar-out');

    rerender(<UnsavedChangesBar dirty={false} onDiscard={onDiscard} onSave={onSave} />);

    const closingRegion = container.querySelector('[data-state="closed"]') as HTMLElement | null;
    expect(closingRegion).not.toBeNull();
    expect(closingRegion).toHaveAttribute('aria-hidden', 'true');
    expect(closingRegion?.firstElementChild?.className).toContain('pointer-events-none');

    const discardBtn = screen.getByRole('button', { name: '放弃修改', hidden: true });
    const saveBtn = screen.getByRole('button', { name: '保存当前设置', hidden: true });
    expect(discardBtn).toBeDisabled();
    expect(saveBtn).toBeDisabled();
    fireEvent.click(discardBtn);
    fireEvent.click(saveBtn);
    expect(onDiscard).not.toHaveBeenCalled();
    expect(onSave).not.toHaveBeenCalled();

    fireEvent.animationEnd(closingRegion!);
    expect(container).toBeEmptyDOMElement();

    rerender(<UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />);
    rerender(<UnsavedChangesBar dirty={false} onDiscard={onDiscard} onSave={onSave} />);
    expect(container.querySelector('[data-state="closed"]')).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(container).toBeEmptyDOMElement();
  });

  it('unmounts immediately when prefers-reduced-motion: reduce matches', () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(prefers-reduced-motion: reduce)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const { container, rerender } = render(
        <UnsavedChangesBar dirty onDiscard={vi.fn()} onSave={vi.fn()} />
      );
      expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

      rerender(<UnsavedChangesBar dirty={false} onDiscard={vi.fn()} onSave={vi.fn()} />);
      expect(container).toBeEmptyDOMElement();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it('supports keyboard activation via Tab, Enter, and Space, and recovers after saving finishes', async () => {
    const user = userEvent.setup();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { rerender } = render(
      <UnsavedChangesBar dirty={false} onDiscard={onDiscard} onSave={onSave} />
    );
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();

    rerender(<UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />);
    const region = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(region).toHaveAttribute('data-state', 'open');
    expect(region).not.toHaveAttribute('aria-hidden');

    await user.tab();
    expect(screen.getByRole('button', { name: '放弃修改' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onDiscard).toHaveBeenCalledTimes(1);

    await user.tab();
    expect(screen.getByRole('button', { name: '保存当前设置' })).toHaveFocus();
    await user.keyboard(' ');
    expect(onSave).toHaveBeenCalledTimes(1);

    // Simulate failed save: saving toggles true -> false while still dirty
    rerender(<UnsavedChangesBar dirty saving onDiscard={onDiscard} onSave={onSave} />);
    expect(screen.getByRole('button', { name: '保存中...' })).toBeDisabled();

    rerender(<UnsavedChangesBar dirty saving={false} onDiscard={onDiscard} onSave={onSave} />);
    const saveBtn = screen.getByRole('button', { name: '保存当前设置' });
    expect(saveBtn).toBeEnabled();
    expect(screen.getByRole('status')).not.toHaveTextContent('正在保存中');
    await user.click(saveBtn);
    expect(onSave).toHaveBeenCalledTimes(2);
  });

  it('cancels exit animation and re-enables actions when dirty becomes true again while closing', () => {
    vi.useFakeTimers();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { container, rerender } = render(
      <UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />
    );

    rerender(<UnsavedChangesBar dirty={false} onDiscard={onDiscard} onSave={onSave} />);
    expect(container.querySelector('[data-state="closed"]')).toHaveAttribute('aria-hidden', 'true');

    // Re-dirty before the exit animation completes
    rerender(<UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />);
    const reopened = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(reopened).toHaveAttribute('data-state', 'open');
    expect(reopened).not.toHaveAttribute('aria-hidden');
    expect(screen.getByRole('button', { name: '放弃修改' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '保存当前设置' })).toBeEnabled();

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS * 2);
    });
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();
  });
});
