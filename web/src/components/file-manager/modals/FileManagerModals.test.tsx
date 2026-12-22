import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { BatchRenameModal } from './BatchRenameModal';
import { CompareStrmModal } from './CompareStrmModal';
import { LocalOrganizeModal } from './LocalOrganizeModal';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { installFetchRouter, makeFmEntry, makeTask } from '../../../test/fixtures';

describe('FileManagerModals destructive gates', () => {
  it('BatchRenameModal blocks execution on conflicts and executes when preview is clean', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onDone = vi.fn();
    const onClose = vi.fn();
    let returnConflict = true;

    const calls = installFetchRouter({
      'POST /api/fm/batch-rename/preview': () =>
        returnConflict
          ? [
              {
                id: 'f1',
                old_name: 'ep1.mkv',
                new_name: 'Show S01E01.mkv',
                changed: true,
                conflict: '目标名称重复',
              },
            ]
          : [
              {
                id: 'f1',
                old_name: 'ep1.mkv',
                new_name: 'Show S01E01.mkv',
                changed: true,
                conflict: null,
              },
            ],
      'POST /api/fm/batch-rename/execute': () => ({ succeeded: 1, failed: 0, errors: [] }),
    });

    render(
      <BatchRenameModal
        medium="local"
        driveId=""
        items={[makeFmEntry({ id: 'f1', name: 'ep1.mkv' })]}
        onClose={onClose}
        onDone={onDone}
        notify={notify}
      />
    );

    // Wait for debounced preview with conflict
    expect(await screen.findByText(/发现 1 处名称冲突/)).toBeInTheDocument();
    const execBtn = screen.getByRole('button', { name: /执行重命名/ });
    expect(execBtn).toBeDisabled();

    // Update rule to trigger clean preview
    returnConflict = false;
    const titleInput = screen.getByPlaceholderText(/例如：葬送的芙莉莲/);
    await user.type(titleInput, 'Show');

    await waitFor(() => {
      expect(screen.queryByText(/发现 1 处名称冲突/)).not.toBeInTheDocument();
      expect(execBtn).toBeEnabled();
    });

    await user.click(execBtn);
    await waitFor(() => {
      const execCall = calls.find((c) => c.url === '/api/fm/batch-rename/execute');
      expect(execCall?.body).toEqual({
        medium: 'local',
        drive_id: '',
        items: [
          {
            id: 'f1',
            old_name: 'ep1.mkv',
            new_name: 'Show S01E01.mkv',
            changed: true,
            conflict: null,
          },
        ],
      });
    });
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('CompareStrmModal deletes orphan STRM files only after confirmation', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();

    const calls = installFetchRouter({
      'POST /api/fm/compare-strm': () => ({
        matched_count: 10,
        missing_local: [],
        orphan_local: [{ local_path: '/data/strm/Movies/Orphan.strm', rel_path: 'Orphan.strm' }],
        local_strm_dir: '/data/strm/Movies',
      }),
      'POST /api/fm/delete': () => ({ succeeded: 1, failed: 0, errors: [] }),
    });

    render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/Movies"
          tasks={[
            makeTask({ id: 'task-1', drive_id: 'drv-1', strm_output_dir: '/data/strm/Movies' }),
          ]}
          onClose={vi.fn()}
          notify={notify}
        />
      </ConfirmProvider>
    );

    // Switch to orphan tab after initial auto-compare
    const orphanTab = await screen.findByRole('tab', { name: /本地孤儿/ });
    await user.click(orphanTab);
    expect(await screen.findByText('Orphan.strm')).toBeInTheDocument();

    // Cancel confirmation via ConfirmDialog -> no delete call
    await user.click(screen.getByRole('button', { name: /清理全部孤儿/ }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(calls.filter((c) => c.url === '/api/fm/delete')).toHaveLength(0);

    // Confirm via ConfirmDialog -> calls POST /api/fm/delete with orphan paths
    await user.click(screen.getByRole('button', { name: /清理全部孤儿/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      const delCall = calls.find((c) => c.url === '/api/fm/delete');
      expect(delCall?.body).toEqual({
        medium: 'local',
        item_ids: ['/data/strm/Movies/Orphan.strm'],
      });
    });
  });

  it('LocalOrganizeModal runs dry-run first and gates live cleanup on dry-run findings', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onDone = vi.fn();

    const calls = installFetchRouter({
      'POST /api/fm/local-organize': (req) => ({
        dry_run: req.body.dry_run,
        empty_dirs: 2,
        orphan_metas: 1,
        zero_files: 0,
        deleted_total: req.body.dry_run ? 0 : 3,
        items: [{ path: '/data/strm/EmptyDir', kind: 'empty_dir', detail: '空目录' }],
      }),
    });

    render(
      <LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={onDone} notify={notify} />
    );

    // Initial dry-run scan runs automatically
    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(3\)/ });
    expect(cleanBtn).toBeEnabled();
    expect(calls[0].body).toMatchObject({
      root_path: '/data/strm',
      dry_run: true,
    });

    // Execute live cleanup
    await user.click(cleanBtn);
    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
    expect(calls[1].body).toMatchObject({
      root_path: '/data/strm',
      dry_run: false,
    });
    expect(onDone).toHaveBeenCalledTimes(1);
    // After live cleanup (report.dry_run === false), execute button is disabled again until re-dry-run
    expect(screen.getByRole('button', { name: /确认清理 \(3\)/ })).toBeDisabled();
  });
});
