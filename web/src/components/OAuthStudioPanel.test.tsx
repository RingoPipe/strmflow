import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeConfig, makeDrive, makePool } from '../test/fixtures';
import { Modal } from './ui/Modal';

describe('OAuthStudioPanel local lazy boundaries', () => {
  it('isolates sub-tab chunk failure inside LazyChunkBoundary, keeps UnderlineTabs interactive, and recovers on retry', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldFailPoolTab = true;

    try {
      vi.resetModules();
      vi.doMock('./AccountPoolTab', () => ({
        get AccountPoolTab() {
          if (shouldFailPoolTab) {
            throw new TypeError(
              'Failed to fetch dynamically imported module: AccountPoolTab-chunk.js'
            );
          }
          return function MockAccountPoolTab() {
            return <div data-testid="recovered-pool-tab">号池列表已恢复</div>;
          };
        },
      }));

      const [{ OAuthStudioPanel }, { ConfirmProvider }] = await Promise.all([
        import('./OAuthStudioPanel'),
        import('./UiPrimitives'),
      ]);

      render(
        <ConfirmProvider>
          <OAuthStudioPanel
            config={makeConfig()}
            accounts={[makeAccount({ id: 'acc-1', name: '主媒体库 OAuth-01' })]}
            pools={[makePool({ id: 'pool-1', name: '主力池' })]}
            accountHealth={[]}
            drives={[makeDrive()]}
            onSaveConfig={vi.fn().mockResolvedValue(undefined)}
            onRefreshAll={vi.fn().mockResolvedValue(undefined)}
            notify={vi.fn()}
          />
        </ConfirmProvider>
      );

      // Initial accounts list is rendered
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();

      // Switch to 号池与调度 sub-tab which rejects on first load
      await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent('号池与调度 加载失败');
      expect(alert).toHaveTextContent(
        'Failed to fetch dynamically imported module: AccountPoolTab-chunk.js'
      );

      // UnderlineTabs header remains interactive so user can switch back to accounts tab
      expect(screen.getByRole('tab', { name: /账号列表/ })).toBeInTheDocument();
      await user.click(screen.getByRole('tab', { name: /账号列表/ }));
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();
      expect(screen.queryByText('号池与调度 加载失败')).not.toBeInTheDocument();

      // Switch back to failed tab, then retry once network recovers
      await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
      expect(await screen.findByRole('alert')).toHaveTextContent('号池与调度 加载失败');

      shouldFailPoolTab = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-pool-tab')).toBeInTheDocument();
    } finally {
      vi.doUnmock('./AccountPoolTab');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });

  it('isolates EditAccountModal chunk failure inside LazyModalSlot while keeping account table and search filter intact', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldFailEditModal = true;

    try {
      vi.resetModules();
      vi.doMock('./accounts/modals/EditAccountModal', () => ({
        get EditAccountModal() {
          if (shouldFailEditModal) {
            throw new TypeError('Failed to fetch dynamically imported module: EditAccountModal.js');
          }
          return function MockEditAccountModal({
            open,
            account,
            onClose,
          }: {
            open: boolean;
            account: { name: string };
            onClose: () => void;
          }) {
            return (
              <Modal open={open} title={`编辑账号 - ${account.name}`} onClose={onClose}>
                <div data-testid="recovered-edit-modal">已加载编辑弹窗</div>
              </Modal>
            );
          };
        },
      }));

      const [{ OAuthStudioPanel }, { ConfirmProvider }] = await Promise.all([
        import('./OAuthStudioPanel'),
        import('./UiPrimitives'),
      ]);

      render(
        <ConfirmProvider>
          <OAuthStudioPanel
            config={makeConfig()}
            accounts={[
              makeAccount({
                id: 'acc-1',
                name: '主媒体库 OAuth-01',
                email: 'media.primary@gmail.com',
              }),
            ]}
            pools={[]}
            accountHealth={[]}
            drives={[]}
            onSaveConfig={vi.fn().mockResolvedValue(undefined)}
            onRefreshAll={vi.fn().mockResolvedValue(undefined)}
            notify={vi.fn()}
          />
        </ConfirmProvider>
      );

      // Type a filter query in the parent table before opening the modal
      const searchInput = screen.getByPlaceholderText(/搜索/);
      await user.type(searchInput, 'media.primary');
      expect(searchInput).toHaveValue('media.primary');
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();

      // Open EditAccountModal -> chunk fails locally
      await user.click(screen.getByRole('button', { name: /编辑/ }));
      expect(await screen.findByRole('dialog', { name: '编辑账号 加载失败' })).toBeInTheDocument();
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Failed to fetch dynamically imported module: EditAccountModal.js'
      );

      // Retry recovers modal cleanly
      shouldFailEditModal = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-edit-modal')).toBeInTheDocument();

      // Close modal -> underlying table and filter query remained intact
      await user.keyboard('{Escape}');
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(searchInput).toHaveValue('media.primary');
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();
    } finally {
      vi.doUnmock('./accounts/modals/EditAccountModal');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });
});
