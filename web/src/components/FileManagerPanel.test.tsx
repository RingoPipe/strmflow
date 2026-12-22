import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { FileManagerPanel } from './FileManagerPanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { installFetchRouter, makeDrive, makeFmEntry, makeMedium, makeTask } from '../test/fixtures';

describe('FileManagerPanel single rename, delete confirmation, and transfer flows', () => {
  it('supports single rename, respects delete confirmation gate, and copies/moves selected files across dual panes', async () => {
    const user = userEvent.setup();

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const gdMedium = makeMedium({
      id: 'gdrive:drv-1',
      medium: 'gdrive',
      group: 'gdrive',
      drive_id: 'drv-1',
      label: 'Media Drive',
      subtitle: 'Media Drive',
      root_path: '/',
    });

    const entryA = makeFmEntry({
      id: 'gd-file-1',
      name: 'Inception.mkv',
      path: '/Inception.mkv',
    });

    const calls = installFetchRouter({
      'GET /api/fm/media': () => [gdMedium, localMedium],
      'GET /api/fm/list': (req) => {
        if (req.url.includes('medium=gdrive')) {
          return {
            medium: 'gdrive',
            drive_id: 'drv-1',
            current_path: '/',
            current_id: 'drv-1',
            source: 'tree',
            read_only: false,
            breadcrumbs: [{ name: 'Media Drive', path: '/', id: 'drv-1' }],
            entries: [entryA],
          };
        }
        return {
          medium: 'local',
          drive_id: '',
          current_path: '/data/strm',
          current_id: '/data/strm',
          source: 'local',
          read_only: false,
          breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
          entries: [],
        };
      },
      'POST /api/fm/rename': () => ({ ok: true }),
      'POST /api/fm/delete': () => ({ succeeded: 1, failed: 0, errors: [] }),
      'POST /api/fm/copy': () => ({ succeeded: 1, failed: 0, errors: [] }),
      'POST /api/fm/move': () => ({ succeeded: 1, failed: 0, errors: [] }),
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    render(
      <ConfirmProvider>
        <FileManagerPanel />
      </ConfirmProvider>
    );

    // Wait for file entry to render in left pane
    const rowText = await screen.findByText('Inception.mkv');
    expect(rowText).toBeInTheDocument();

    // Select the row via its checkbox
    const checkboxes = screen.getAllByRole('checkbox');
    await user.click(checkboxes[1]);

    // Single rename via row action button
    await user.click(screen.getByTitle('重命名 (F2)'));
    const renameInput = await screen.findByDisplayValue('Inception.mkv');
    await user.clear(renameInput);
    await user.type(renameInput, 'Inception (2010).mkv');
    await user.click(screen.getByRole('button', { name: '确定' }));

    await waitFor(() => {
      const renameCall = calls.find((c) => c.method === 'POST' && c.url === '/api/fm/rename');
      expect(renameCall?.body).toEqual({
        medium: 'gdrive',
        drive_id: 'drv-1',
        item_id: 'gd-file-1',
        new_name: 'Inception (2010).mkv',
      });
    });

    // Delete canceled via ConfirmDialog -> no POST /api/fm/delete
    await user.click(screen.getByTitle('移入回收站 (Del)'));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(calls.filter((c) => c.url === '/api/fm/delete')).toHaveLength(0);

    // Delete confirmed via ConfirmDialog -> calls POST /api/fm/delete with item_ids
    await user.click(screen.getByTitle('移入回收站 (Del)'));
    await user.click(await screen.findByRole('button', { name: '移入回收站' }));
    await waitFor(() => {
      const delCall = calls.find((c) => c.method === 'POST' && c.url === '/api/fm/delete');
      expect(delCall?.body).toEqual({
        medium: 'gdrive',
        drive_id: 'drv-1',
        item_ids: ['gd-file-1'],
      });
    });

    // Switch to dual pane, re-select item, and copy/move to peer pane
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    await user.click(screen.getAllByRole('checkbox')[1]);
    const copyBtn = await screen.findByRole('button', { name: /复制到对侧/ });
    await user.click(copyBtn);
    await waitFor(() => {
      const copyCall = calls.find((c) => c.method === 'POST' && c.url === '/api/fm/copy');
      expect(copyCall?.body).toEqual({
        src_medium: 'gdrive',
        src_drive_id: 'drv-1',
        item_ids: ['gd-file-1'],
        dst_medium: 'local',
        dst_drive_id: '',
        dst_path: '/data/strm',
        dst_folder_id: '/data/strm',
        delete_source: false,
      });
    });

    await waitFor(() => {
      expect(screen.getAllByRole('checkbox').length).toBeGreaterThan(1);
    });
    await user.click(screen.getAllByRole('checkbox')[1]);
    const moveBtn = await screen.findByRole('button', { name: /移动到对侧/ });
    await user.click(moveBtn);
    await waitFor(() => {
      const moveCall = calls.find((c) => c.method === 'POST' && c.url === '/api/fm/move');
      expect(moveCall?.body.src_medium).toBe('gdrive');
      expect(moveCall?.body.dst_medium).toBe('local');
      expect(moveCall?.body.item_ids).toEqual(['gd-file-1']);
    });
  });
});
