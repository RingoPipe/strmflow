import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { installFetchRouter, jsonResponse, makeDrive } from '../../../test/fixtures';
import * as appDomainsStore from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';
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
  const onRefreshAll = vi
    .spyOn(appDomainsStore, 'refreshAccountsDomain')
    .mockResolvedValue(undefined);

  const view = render(
    <ConfirmProvider>
      <DiscoveredDrivesModal
        discovered={discovered}
        drives={drives}
        onClose={onClose}
        {...overrides}
      />
    </ConfirmProvider>
  );

  return { ...view, discovered, drives, onClose, onRefreshAll };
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
    const { onRefreshAll } = renderModal();

    await user.click(screen.getByRole('button', { name: '一键添加全部' }));

    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
    expect(calls.map((c) => c.body.drive_id)).toEqual(['drv-new-1', 'drv-new-2']);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已批量添加 2 个共享盘' })
    );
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
    const { onRefreshAll } = renderModal();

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已移除共享盘「Movies Drive」' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Confirm removal -> API error
    shouldFail = true;
    await user.click(screen.getByRole('button', { name: '移除' }));
    await user.click(screen.getByRole('button', { name: '确认移除' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.stringContaining('drive busy') })
      );
    });
  });

  it('closes via close button and Escape key', async () => {
    const user = userEvent.setup();
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('disables single-row add while in flight and notifies on error', async () => {
    const user = userEvent.setup();
    let rejectSave!: (reason?: unknown) => void;
    const calls = installFetchRouter({
      'POST /api/drives': () =>
        new Promise((_, reject) => {
          rejectSave = reject;
        }),
    });
    const { onRefreshAll } = renderModal();

    const addButtons = screen.getAllByRole('button', { name: '添加' });
    await user.click(addButtons[0]);

    const busyBtn = await screen.findByRole('button', { name: '添加中...' });
    expect(busyBtn).toBeDisabled();
    expect(screen.getByRole('button', { name: '一键添加全部' })).toBeDisabled();
    expect(calls).toHaveLength(1);

    rejectSave(new Error('permission denied'));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'permission denied' })
      );
    });
    expect(onRefreshAll).not.toHaveBeenCalled();
    expect(screen.getAllByRole('button', { name: '添加' })).toHaveLength(2);
  });

  it('disables buttons during batch add, summarizes partial failures, and refreshes', async () => {
    const user = userEvent.setup();
    let resolveFirst!: (value: ReturnType<typeof makeDrive>) => void;
    const calls = installFetchRouter({
      'POST /api/drives': (req) => {
        if (req.body.drive_id === 'drv-new-1') {
          return new Promise((resolve) => {
            resolveFirst = resolve;
          });
        }
        return jsonResponse({ error: 'quota exceeded' }, 429);
      },
    });
    const { onRefreshAll } = renderModal();

    await user.click(screen.getByRole('button', { name: '一键添加全部' }));

    const busyBatchBtn = await screen.findByRole('button', { name: '添加中...' });
    expect(busyBatchBtn).toBeDisabled();
    for (const btn of screen.getAllByRole('button', { name: '添加' })) {
      expect(btn).toBeDisabled();
    }

    resolveFirst(makeDrive({ drive_id: 'drv-new-1', drive_name: 'Anime Drive' }));

    await waitFor(() => {
      expect(calls).toHaveLength(2);
      expect(onRefreshAll).toHaveBeenCalledTimes(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: expect.stringContaining('成功 1 个，失败 1 个'),
      })
    );
    expect(screen.getByRole('button', { name: '一键添加全部' })).toBeEnabled();
  });

  it('reports all-failed batch add, handles refresh failure, and passes axe-core', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/drives': () => jsonResponse({ error: 'backend unavailable' }, 503),
    });
    const { onRefreshAll } = renderModal();
    onRefreshAll.mockRejectedValueOnce(new Error('refresh failed'));

    expect(
      (
        await axe.run(screen.getByRole('dialog'), {
          rules: { 'color-contrast': { enabled: false } },
        })
      ).violations
    ).toEqual([]);

    await user.click(screen.getByRole('button', { name: '一键添加全部' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('批量添加失败（2 个）'),
        })
      );
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: 'refresh failed',
        })
      );
    });
  });

  it('renders empty state when no shared drives are discovered', () => {
    renderModal({
      discovered: {
        accountId: 'acc-1',
        email: 'empty@example.com',
        shared_drives: [],
      },
      drives: [],
    });

    expect(screen.getByText('当前账号未发现可访问的共享盘')).toBeInTheDocument();
  });

  it('locks remove button with aria-busy while delete request is in flight', async () => {
    const user = userEvent.setup();
    let resolveDelete!: (value: { ok: boolean }) => void;
    const calls = installFetchRouter({
      'DELETE /api/drives/drv-existing': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveDelete = resolve;
        }),
    });
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: '移除' }));
    await user.click(screen.getByRole('button', { name: '确认移除' }));

    const removingBtn = await screen.findByRole('button', { name: '移除中...' });
    expect(removingBtn).toBeDisabled();
    expect(removingBtn).toHaveAttribute('aria-busy', 'true');
    expect(calls).toHaveLength(1);

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    resolveDelete({ ok: true });
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: '移除中...' })).not.toBeInTheDocument();
    });
  });
});
