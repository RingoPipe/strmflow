import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { SelectedSaBatchBar } from './SelectedSaBatchBar';

describe('SelectedSaBatchBar', () => {
  it('renders nothing when selectedCount is 0', () => {
    const { container } = render(
      <SelectedSaBatchBar selectedCount={0} onOpenCleanup={vi.fn()} onClearSelection={vi.fn()} />
    );
    expect(container.firstChild).toBeNull();
  });

  it('displays selected count and invokes cleanup and clear callbacks', async () => {
    const user = userEvent.setup();
    const onOpenCleanup = vi.fn();
    const onClearSelection = vi.fn();

    render(
      <SelectedSaBatchBar
        selectedCount={4}
        onOpenCleanup={onOpenCleanup}
        onClearSelection={onClearSelection}
      />
    );

    expect(screen.getByText(/已勾选/)).toHaveTextContent('已勾选 4 个 SA');

    await user.click(screen.getByRole('button', { name: /联动清理流 \(4\)/ }));
    expect(onOpenCleanup).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '清空选择' }));
    expect(onClearSelection).toHaveBeenCalledTimes(1);
  });
});
