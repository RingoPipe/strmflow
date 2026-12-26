import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { StorageTabKey } from './storageHelpers';
import { StoragePanelHeaderActions } from './StoragePanelHeaderActions';

function renderActions(
  overrides: Partial<{
    tab: StorageTabKey;
    rcloneTargetsCount: number;
    refreshingRclone: boolean;
    saving: boolean;
    isDirty: boolean;
    onRefreshAllRclone: () => Promise<void>;
    onOpenAddRclone: () => void;
    onOpenAddAlist: () => void;
    onOpenAddMount: () => void;
    onSaveSharedRegex: () => Promise<void>;
  }> = {}
) {
  const props = {
    tab: 'rclone' as StorageTabKey,
    rcloneTargetsCount: 0,
    refreshingRclone: false,
    saving: false,
    isDirty: false,
    onRefreshAllRclone: vi.fn(async () => {}),
    onOpenAddRclone: vi.fn(),
    onOpenAddAlist: vi.fn(),
    onOpenAddMount: vi.fn(),
    onSaveSharedRegex: vi.fn(async () => {}),
    ...overrides,
  };
  const view = render(<StoragePanelHeaderActions {...props} />);
  return { ...view, props };
}

describe('StoragePanelHeaderActions', () => {
  it('renders Rclone actions with conditional refresh button and busy spinner state', async () => {
    const user = userEvent.setup();
    const { rerender, props } = renderActions({ tab: 'rclone', rcloneTargetsCount: 0 });

    expect(screen.queryByRole('button', { name: /刷新 Rclone 缓存/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /添加 Rclone/ }));
    expect(props.onOpenAddRclone).toHaveBeenCalledTimes(1);

    rerender(<StoragePanelHeaderActions {...props} rcloneTargetsCount={2} />);
    const refreshBtn = screen.getByRole('button', { name: /刷新 Rclone 缓存/ });
    expect(refreshBtn).toBeEnabled();
    await user.click(refreshBtn);
    expect(props.onRefreshAllRclone).toHaveBeenCalledTimes(1);

    rerender(
      <StoragePanelHeaderActions {...props} rcloneTargetsCount={2} refreshingRclone={true} />
    );
    const busyRefreshBtn = screen.getByRole('button', { name: /刷新 Rclone 缓存/ });
    expect(busyRefreshBtn).toBeDisabled();
    expect(busyRefreshBtn.querySelector('svg')).toHaveClass('animate-spin');
  });

  it('renders Alist and Mount add buttons and invokes their callbacks', async () => {
    const user = userEvent.setup();
    const { rerender, props } = renderActions({ tab: 'alist' });

    await user.click(screen.getByRole('button', { name: /添加 Alist/ }));
    expect(props.onOpenAddAlist).toHaveBeenCalledTimes(1);

    rerender(<StoragePanelHeaderActions {...props} tab="mount" />);
    await user.click(screen.getByRole('button', { name: /添加检测组/ }));
    expect(props.onOpenAddMount).toHaveBeenCalledTimes(1);
  });

  it('renders shared regex save button across clean, dirty, and saving states', async () => {
    const user = userEvent.setup();
    const { rerender, props } = renderActions({
      tab: 'shared_regex',
      isDirty: false,
      saving: false,
    });

    const saveBtn = screen.getByRole('button', { name: /保存规则/ });
    expect(saveBtn).toBeDisabled();

    rerender(<StoragePanelHeaderActions {...props} tab="shared_regex" isDirty={true} />);
    expect(saveBtn).toBeEnabled();
    await user.click(saveBtn);
    expect(props.onSaveSharedRegex).toHaveBeenCalledTimes(1);

    rerender(
      <StoragePanelHeaderActions {...props} tab="shared_regex" isDirty={true} saving={true} />
    );
    const savingBtn = screen.getByRole('button', { name: /保存中.../ });
    expect(savingBtn).toBeDisabled();
  });
});
