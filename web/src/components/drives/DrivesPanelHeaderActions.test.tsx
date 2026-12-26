import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DrivesPanelHeaderActions } from './DrivesPanelHeaderActions';

describe('DrivesPanelHeaderActions', () => {
  it('renders import and add buttons and wires click handlers', async () => {
    const user = userEvent.setup();
    const onOpenImportModal = vi.fn();
    const onOpenAddModal = vi.fn();

    render(
      <DrivesPanelHeaderActions
        onOpenImportModal={onOpenImportModal}
        onOpenAddModal={onOpenAddModal}
      />
    );

    await user.click(screen.getByRole('button', { name: /导入快照/ }));
    await user.click(screen.getByRole('button', { name: /添加网盘/ }));

    expect(onOpenImportModal).toHaveBeenCalledTimes(1);
    expect(onOpenAddModal).toHaveBeenCalledTimes(1);
  });
});
