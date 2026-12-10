import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../UiPrimitives';
import { installFetchRouter, jsonResponse, makeDrive } from '../../../test/fixtures';
import { DiscoveredDrivesModal, type DiscoveredDrivesData } from './DiscoveredDrivesModal';

function renderModal(overrides: Partial<React.ComponentProps<typeof DiscoveredDrivesModal>> = {}) {
  const discovered: DiscoveredDrivesData = {
    accountId: 'acc-1',
    email: 'admin@example.com',
    shared_drives: [
      { id: 'drv-existing', name: 'Movies Drive' },
      { id: 'drv-new-1', name: 'Anime Drive' },
      { id: 'drv-new-2', name: 'Music Drive' },
    ],
  };
  const drives = [makeDrive({ drive_id: 'drv-existing', drive_name: 'Movies Drive' })];
  const onClose = vi.fn();
  const onRefreshAll = vi.fn().mockResolvedValue(undefined);
  const notify = vi.fn();

  const view = render(
    <ConfirmProvider>
      <DiscoveredDrivesModal
        discovered={discovered}
        drives={drives}
        onClose={onClose}
        onRefreshAll={onRefreshAll}
        notify={notify}
        {...overrides}
      />
    </ConfirmProvider>
  );

  return { ...view, discovered, drives, onClose, onRefreshAll, notify };
}

describe('DiscoveredDrivesModal', () => {
  it('renders discovered drives with existing vs new states and adds a single drive', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/drives': () => makeDrive({ drive_id: 'drv-new-1', drive_name: 'Anime Drive' }),
    });
    const { onRefreshAll } = renderModal();

    expect(screen.getByRole('dialog')).toHaveAttribute('aria-modal', 'true');
    expect(
      screen.getByRole('heading', { name: '可访问共享盘 - admin@example.com (3)' })
    ).toBeInTheDocument();
    expect(screen.getByText('Movies Drive')).toBeInTheDocument();
    expect(screen.getByText('drv-existing')).toBeInTheDocument();
    expect(screen.getByText('已添加')).toBeInTheDocument();

    const addButtons = screen.getAllByRole('button', { name: '添加' });
    expect(addButtons).toHaveLength(2);

    await user.click(addButtons[0]);

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/drives',
      body: {
        drive_id: 'drv-new-1',
        account_id: 'acc-1',
        drive_name: 'Anime Drive',
        is_team_drive: true,
      },
    });
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('batch adds only non-existing drives and reports count', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/drives': (req) =>
        makeDrive({ drive_id: req.body.drive_id, drive_name: req.body.drive_name }),
    });
    const { notify, onRefreshAll } = renderModal();

    await user.click(screen.getByRole('button', { name: '一键添加全部' }));

    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
    expect(calls.map((c) => c.body.drive_id)).toEqual(['drv-new-1', 'drv-new-2']);
    expect(notify).toHaveBeenCalledWith('success', '已批量添加 2 个共享盘');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('confirms before removing an existing drive and handles delete success and error', async () => {
    const user = userEvent.setup();
    let shouldFail = false;
    const calls = installFetchRouter({
      'DELETE /api/drives/drv-existing': () => {
        if (shouldFail) {
          return jsonResponse({ error: 'drive busy' }, 409);
        }
        return { ok: true };
      },
    });
    const { notify, onRefreshAll } = renderModal();

    // Cancel confirmation -> no API call
    await user.click(screen.getByRole('button', { name: '移除' }));
    expect(screen.getByText('确认移除共享盘「Movies Drive」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(calls).toHaveLength(0);

    // Confirm removal -> API succeeds
    await user.click(screen.getByRole('button', { name: '移除' }));
    await user.click(screen.getByRole('button', { name: '确认移除' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({ method: 'DELETE', url: '/api/drives/drv-existing' });
    expect(notify).toHaveBeenCalledWith('info', '已移除共享盘「Movies Drive」');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Confirm removal -> API error
    shouldFail = true;
    await user.click(screen.getByRole('button', { name: '移除' }));
    await user.click(screen.getByRole('button', { name: '确认移除' }));

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', expect.stringContaining('drive busy'));
    });
  });

  it('closes via close button and Escape key', async () => {
    const user = userEvent.setup();
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});
