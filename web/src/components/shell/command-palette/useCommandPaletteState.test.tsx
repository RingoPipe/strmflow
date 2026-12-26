import { createRef } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  useCommandPaletteState,
  type UseCommandPaletteStateOptions,
} from './useCommandPaletteState';

function PaletteStateHarness(props: UseCommandPaletteStateOptions) {
  const state = useCommandPaletteState(props);

  return (
    <div>
      <input
        ref={state.inputRef}
        aria-label="palette-query"
        value={state.query}
        onChange={(e) => state.handleQueryChange(e.target.value)}
        onKeyDown={state.handleInputKeyDown}
      />
      <output data-testid="active-index">{state.activeIndex}</output>
      <output data-testid="active-option-id">{state.activeOptionId ?? 'none'}</output>
      <output data-testid="result-count">{state.filtered.length}</output>
      <button
        type="button"
        onClick={() => {
          const event = new Event('focus');
          state.handleOpenAutoFocus(event);
        }}
      >
        open-focus
      </button>
      <button
        type="button"
        onClick={() => {
          const event = new Event('focus');
          state.handleCloseAutoFocus(event);
        }}
      >
        close-focus
      </button>
      <div role="listbox" id={state.listboxId}>
        {state.filtered.map((item, idx) => (
          <button
            key={item.id}
            ref={state.setOptionRef(idx)}
            id={state.getOptionId(idx)}
            type="button"
            role="option"
            aria-selected={idx === state.activeIndex}
            onClick={() => state.executeItem(item)}
          >
            {item.label}
          </button>
        ))}
      </div>
    </div>
  );
}

describe('useCommandPaletteState', () => {
  it('supports keyboard wrap-around, empty-result keyboard no-op, and query reset on reopen', () => {
    const onOpenChange = vi.fn();
    const onNavigate = vi.fn();
    const onSelectTheme = vi.fn();
    const onOpenApprovalsModal = vi.fn();

    const baseProps: UseCommandPaletteStateOptions = {
      open: true,
      onOpenChange,
      activeTab: 'dashboard',
      theme: 'fog-light',
      approvalCount: 2,
      onNavigate,
      onSelectTheme,
      onOpenApprovalsModal,
    };

    const { rerender } = render(<PaletteStateHarness {...baseProps} />);
    const input = screen.getByLabelText('palette-query');
    const total = Number(screen.getByTestId('result-count').textContent);
    expect(total).toBeGreaterThan(2);
    expect(screen.getByTestId('active-index')).toHaveTextContent('0');

    // ArrowUp from index 0 wraps to last item.
    fireEvent.keyDown(input, { key: 'ArrowUp' });
    expect(screen.getByTestId('active-index')).toHaveTextContent(String(total - 1));

    // ArrowDown from last item wraps back to 0.
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(screen.getByTestId('active-index')).toHaveTextContent('0');

    // Filter to empty results: ArrowDown/ArrowUp/Enter are safe no-ops.
    fireEvent.change(input, { target: { value: 'no-such-command-xyz' } });
    expect(screen.getByTestId('result-count')).toHaveTextContent('0');
    expect(screen.getByTestId('active-index')).toHaveTextContent('-1');
    expect(screen.getByTestId('active-option-id')).toHaveTextContent('none');

    fireEvent.keyDown(input, { key: 'ArrowDown' });
    fireEvent.keyDown(input, { key: 'ArrowUp' });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onOpenChange).not.toHaveBeenCalled();

    // Closing and reopening clears the query and resets selection.
    rerender(<PaletteStateHarness {...baseProps} open={false} />);
    rerender(<PaletteStateHarness {...baseProps} open />);
    expect(input).toHaveValue('');
    expect(screen.getByTestId('active-index')).toHaveTextContent('0');
  });

  it('restores focus to previous connected element, falls back to returnFocusRef, and skips for approvals modal', () => {
    const onOpenChange = vi.fn();
    const onOpenApprovalsModal = vi.fn();
    const fallbackRef = createRef<HTMLButtonElement>();

    render(
      <div>
        <button type="button" ref={fallbackRef}>
          fallback-trigger
        </button>
        <button type="button">prev-focus</button>
        <PaletteStateHarness
          open
          onOpenChange={onOpenChange}
          activeTab="dashboard"
          theme="fog-light"
          approvalCount={1}
          onNavigate={vi.fn()}
          onSelectTheme={vi.fn()}
          onOpenApprovalsModal={onOpenApprovalsModal}
          returnFocusRef={fallbackRef}
        />
      </div>
    );

    const prevBtn = screen.getByRole('button', { name: 'prev-focus' });
    const fallbackBtn = screen.getByRole('button', { name: 'fallback-trigger' });
    const openFocusBtn = screen.getByRole('button', { name: 'open-focus' });
    const closeFocusBtn = screen.getByRole('button', { name: 'close-focus' });

    // Captures previously focused element and restores it on close.
    prevBtn.focus();
    fireEvent.click(openFocusBtn);
    expect(screen.getByLabelText('palette-query')).toHaveFocus();

    fireEvent.click(closeFocusBtn);
    expect(prevBtn).toHaveFocus();

    // When activeElement is body, falls back to returnFocusRef on close.
    prevBtn.blur();
    fireEvent.click(openFocusBtn);
    fireEvent.click(closeFocusBtn);
    expect(fallbackBtn).toHaveFocus();

    // Executing action:approvals skips returning focus so the modal can own focus.
    prevBtn.focus();
    fireEvent.click(openFocusBtn);
    const approvalsOption = screen.getByRole('option', { name: /查看防炸库熔断审批/ });
    fireEvent.click(approvalsOption);
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    fireEvent.click(closeFocusBtn);
    expect(prevBtn).not.toHaveFocus();
    expect(fallbackBtn).not.toHaveFocus();
  });
});
