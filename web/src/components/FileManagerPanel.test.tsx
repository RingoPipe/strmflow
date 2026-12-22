import { useMemo, useState } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { FileManagerPanel } from './FileManagerPanel';
import { BatchRenameModal } from './file-manager/modals/BatchRenameModal';
import { CompareStrmModal } from './file-manager/modals/CompareStrmModal';
import { LocalOrganizeModal } from './file-manager/modals/LocalOrganizeModal';
import { FilePaneRow } from './file-manager/FilePaneRow';
import {
  compareFmEntries,
  FILE_NAME_COLLATOR,
  useFilePaneState,
} from './file-manager/hooks/useFilePaneState';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { installFetchRouter, makeDrive, makeFmEntry, makeMedium, makeTask } from '../test/fixtures';

describe('FileManagerPanel single rename, delete confirmation, and transfer flows', () => {
  it('supports single rename, respects delete confirmation gate, and copies/moves selected files across dual panes', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();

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

    render(
      <ConfirmProvider>
        <FileManagerPanel tasks={[makeTask()]} drives={[makeDrive()]} notify={notify} />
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

describe('FilePaneContextMenu keyboard accessibility and ARIA semantics', () => {
  function setupFileManagerWithEntries() {
    const notify = vi.fn();
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const entryA = makeFmEntry({
      id: 'local-file-1',
      name: 'Inception.mkv',
      path: '/data/strm/Inception.mkv',
    });

    installFetchRouter({
      'GET /api/fm/media': () => [localMedium],
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries: [entryA],
      }),
    });

    render(
      <ConfirmProvider>
        <FileManagerPanel tasks={[makeTask()]} drives={[makeDrive()]} notify={notify} />
      </ConfirmProvider>
    );

    return { notify, entryA };
  }

  it('opens from per-row More actions button with ARIA roles, supports roving focus, and restores focus on Escape without clearing selection', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const moreBtn = screen.getByRole('button', { name: '更多操作 Inception.mkv' });
    expect(moreBtn).toHaveAttribute('aria-haspopup', 'menu');
    expect(moreBtn).toHaveAttribute('aria-expanded', 'false');

    await user.click(moreBtn);

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(menu).toHaveClass(
      'data-[state=open]:animate-popover-in',
      'data-[state=closed]:animate-popover-out'
    );
    expect(moreBtn).toHaveAttribute('aria-expanded', 'true');

    const items = within(menu).getAllByRole('menuitem');
    expect(items.length).toBeGreaterThanOrEqual(6);
    expect(items[0]).toHaveAttribute('tabindex', '0');
    items.slice(1).forEach((item) => {
      expect(item).toHaveAttribute('tabindex', '-1');
    });
    expect(within(menu).getAllByRole('separator').length).toBeGreaterThanOrEqual(2);

    // Focus moves to first menuitem on open
    expect(items[0]).toHaveFocus();

    // ArrowDown moves to second item
    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();
    expect(items[1]).toHaveAttribute('tabindex', '0');
    expect(items[0]).toHaveAttribute('tabindex', '-1');

    // End moves to last item
    await user.keyboard('{End}');
    expect(items[items.length - 1]).toHaveFocus();

    // ArrowDown from last wraps to first
    await user.keyboard('{ArrowDown}');
    expect(items[0]).toHaveFocus();

    // ArrowUp from first wraps to last
    await user.keyboard('{ArrowUp}');
    expect(items[items.length - 1]).toHaveFocus();

    // Home moves to first
    await user.keyboard('{Home}');
    expect(items[0]).toHaveFocus();

    // Escape closes menu, restores focus to trigger, and preserves row selection
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(moreBtn).toHaveAttribute('aria-expanded', 'false');
    expect(moreBtn).toHaveFocus();
    expect(screen.getByRole('checkbox', { name: '选择 Inception.mkv' })).toBeChecked();
  });

  it('opens via Shift+F10 and invokes Copy Path from keyboard while restoring focus', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    const { notify } = setupFileManagerWithEntries();
    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const rowCheckbox = screen.getByRole('checkbox', { name: '选择 Inception.mkv' });
    rowCheckbox.focus();
    expect(rowCheckbox).toHaveFocus();

    fireEvent.keyDown(rowCheckbox, { key: 'F10', shiftKey: true });

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items[0]).toHaveFocus();

    // Navigate to Copy Path (second to last item before Delete) using End then ArrowUp
    await user.keyboard('{End}');
    await user.keyboard('{ArrowUp}');
    const copyPathItem = within(menu).getByRole('menuitem', { name: '复制路径' });
    expect(copyPathItem).toHaveFocus();

    // Invoke Copy Path with Enter
    await user.keyboard('{Enter}');

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('/data/strm/Inception.mkv');
      expect(notify).toHaveBeenCalledWith('info', '已复制路径：/data/strm/Inception.mkv');
    });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(rowCheckbox).toHaveFocus();
  });

  it('opens blank-area menu via Shift+F10 on non-row table element and closes on Tab', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const selectAllCheckbox = screen.getByRole('checkbox', { name: '全选当前目录' });
    selectAllCheckbox.focus();
    fireEvent.keyDown(selectAllCheckbox, { key: 'F10', shiftKey: true });

    const blankMenu = await screen.findByRole('menu', { name: '目录操作菜单' });
    const blankItems = within(blankMenu).getAllByRole('menuitem');
    expect(blankItems[0]).toHaveFocus();
    expect(within(blankMenu).getByRole('menuitem', { name: '刷新列表' })).toBeInTheDocument();

    await user.keyboard('{Tab}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('renders inline directory path input with accessible focus-visible ring and border styles', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '跳转路径' }));
    const pathInput = screen.getByRole('textbox', { name: '输入目录路径' });
    expect(pathInput).toHaveClass('focus-visible:border-ink-success');
    expect(pathInput).not.toHaveClass(
      'focus:outline-none',
      'focus-visible:outline-none',
      'focus-visible:ring-blue-500/40'
    );
  });

  it('lazy-loads AddCustomRootModal and BatchRenameModal on demand', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    // Open lazy AddCustomRootModal from FileManagerPanel toolbar
    await user.click(screen.getByRole('button', { name: /添加本地目录/ }));
    expect(await screen.findByText(/添加本地常用目录/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));

    // Select a file and open lazy BatchRenameModal from FilePaneModals
    await user.click(screen.getByRole('checkbox', { name: '选择 Inception.mkv' }));
    await user.click(screen.getByRole('button', { name: /批量重命名/ }));
    expect(await screen.findByText(/批量重命名（已选/)).toBeInTheDocument();
  });
});

describe('FilePaneTable virtualization and memoized counts', () => {
  it('renders bounded DOM rows for 2,100 entries in single and dual-pane modes while preserving counts, Shift-click range selection, and sorting', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();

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

    const largeEntries = [
      ...Array.from({ length: 100 }, (_, i) =>
        makeFmEntry({
          id: `dir-${i + 1}`,
          name: `Folder-${String(i + 1).padStart(3, '0')}`,
          path: `/Folder-${String(i + 1).padStart(3, '0')}`,
          is_dir: true,
          media_kind: 'folder',
          size: 0,
        })
      ),
      ...Array.from({ length: 2000 }, (_, i) =>
        makeFmEntry({
          id: `file-${i + 1}`,
          name: `Movie-${String(i + 1).padStart(4, '0')}.mkv`,
          path: `/Movie-${String(i + 1).padStart(4, '0')}.mkv`,
          is_dir: false,
          media_kind: 'video',
          size: (i + 1) * 1024,
        })
      ),
    ];

    installFetchRouter({
      'GET /api/fm/media': () => [gdMedium, localMedium],
      'GET /api/fm/list': (req) => ({
        medium: req.url.includes('medium=gdrive') ? 'gdrive' : 'local',
        drive_id: req.url.includes('medium=gdrive') ? 'drv-1' : '',
        current_path: req.url.includes('medium=gdrive') ? '/' : '/data/strm',
        current_id: req.url.includes('medium=gdrive') ? 'drv-1' : '/data/strm',
        source: req.url.includes('medium=gdrive') ? 'tree' : 'local',
        read_only: false,
        breadcrumbs: [{ name: 'Root', path: '/', id: 'root' }],
        entries: largeEntries,
      }),
    });

    render(
      <ConfirmProvider>
        <FileManagerPanel tasks={[makeTask()]} drives={[makeDrive()]} notify={notify} />
      </ConfirmProvider>
    );

    // Wait for initial virtualized entries and memoized footer counts
    expect(await screen.findByText('Folder-001')).toBeInTheDocument();
    expect(screen.getByText(/共 2100 项（文件夹 100，文件 2000）/)).toBeInTheDocument();

    // DOM row count is bounded to viewport + overscan (far below 2100)
    const renderedRows = document.querySelectorAll('tbody tr[data-index]');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(80);

    // Shift-click range selection across rows 0..3 selects 4 items
    const firstRow = screen.getByText('Folder-001').closest('tr')!;
    const fourthRow = screen.getByText('Folder-004').closest('tr')!;
    fireEvent.click(firstRow);
    fireEvent.click(fourthRow, { shiftKey: true });
    expect(screen.getByText('已选 4 项')).toBeInTheDocument();

    // Toggle name sort descending -> Folder-100 moves to top
    await user.click(screen.getByRole('button', { name: '名称' }));
    expect(await screen.findByText('Folder-100')).toBeInTheDocument();

    // Dual-pane mode mounts two virtualized tables, still bounded well below 4200 rows
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    await waitFor(() => {
      expect(screen.getAllByText(/共 2100 项（文件夹 100，文件 2000）/)).toHaveLength(2);
    });
    const dualPaneRows = document.querySelectorAll('tbody tr[data-index]');
    expect(dualPaneRows.length).toBeGreaterThan(0);
    expect(dualPaneRows.length).toBeLessThan(160);
  });

  it('sorts 2,000 and 5,000 entries with the hoisted Intl.Collator preserving zh-Hans-CN numeric case-insensitive order without calling localeCompare', () => {
    const localeCompareSpy = vi.spyOn(String.prototype, 'localeCompare');
    try {
      const sample = [
        makeFmEntry({ id: 'f1', name: 'Episode 10.mkv', is_dir: false }),
        makeFmEntry({ id: 'f2', name: 'episode 2.mkv', is_dir: false }),
        makeFmEntry({ id: 'd1', name: '电影 10', is_dir: true, media_kind: 'folder' }),
        makeFmEntry({ id: 'd2', name: '电影 2', is_dir: true, media_kind: 'folder' }),
        makeFmEntry({ id: 'f3', name: 'Alpha.mkv', is_dir: false }),
        makeFmEntry({ id: 'f4', name: 'beta.mkv', is_dir: false }),
      ];

      const sortedAsc = [...sample].sort((a, b) => compareFmEntries(a, b, 'name', true));
      expect(sortedAsc.map((e) => e.name)).toEqual([
        '电影 2',
        '电影 10',
        'Alpha.mkv',
        'beta.mkv',
        'episode 2.mkv',
        'Episode 10.mkv',
      ]);

      const sortedDesc = [...sample].sort((a, b) => compareFmEntries(a, b, 'name', false));
      expect(sortedDesc.map((e) => e.name)).toEqual([
        '电影 10',
        '电影 2',
        'Episode 10.mkv',
        'episode 2.mkv',
        'beta.mkv',
        'Alpha.mkv',
      ]);

      for (const size of [2000, 5000]) {
        const entries = Array.from({ length: size }, (_, i) => {
          const idx = (i * 7919) % size;
          return makeFmEntry({
            id: `item-${idx}`,
            name: idx % 2 === 0 ? `剧集-${idx}.mkv` : `Episode ${idx}.strm`,
            is_dir: idx < 50,
            media_kind: idx < 50 ? 'folder' : 'video',
          });
        });

        const t0 = performance.now();
        const sorted = [...entries].sort((a, b) => compareFmEntries(a, b, 'name', true));
        const elapsedMs = performance.now() - t0;

        // Verify directories come first and collator order is monotonic within each group
        expect(sorted[0].is_dir).toBe(true);
        expect(sorted[49].is_dir).toBe(true);
        expect(sorted[50].is_dir).toBe(false);
        for (let i = 1; i < 50; i += 1) {
          expect(
            FILE_NAME_COLLATOR.compare(sorted[i - 1].name, sorted[i].name)
          ).toBeLessThanOrEqual(0);
        }
        for (let i = 51; i < sorted.length; i += 1) {
          expect(
            FILE_NAME_COLLATOR.compare(sorted[i - 1].name, sorted[i].name)
          ).toBeLessThanOrEqual(0);
        }
        // Sanity check: hoisted collator stays far faster than per-call localeCompare
        expect(elapsedMs).toBeLessThan(500);
      }

      expect(localeCompareSpy).not.toHaveBeenCalled();
    } finally {
      localeCompareSpy.mockRestore();
    }
  });

  it('mounts fewer than 60 rows for 2,000 entries, updates visible rows on scroll, renders strm targets, and defers local filtering', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });

    const entries = [
      ...Array.from({ length: 100 }, (_, i) =>
        makeFmEntry({
          id: `dir-${i + 1}`,
          name: `Dir-${String(i + 1).padStart(3, '0')}`,
          path: `/data/strm/Dir-${String(i + 1).padStart(3, '0')}`,
          is_dir: true,
          media_kind: 'folder',
          size: 0,
        })
      ),
      ...Array.from({ length: 1900 }, (_, i) =>
        makeFmEntry({
          id: `strm-${i + 1}`,
          name: `Show-${String(i + 1).padStart(4, '0')}.strm`,
          path: `/data/strm/Show-${String(i + 1).padStart(4, '0')}.strm`,
          is_dir: false,
          media_kind: 'strm',
          size: 128,
          strm_target: `https://media.local/shows/${i + 1}.mkv`,
        })
      ),
    ];

    installFetchRouter({
      'GET /api/fm/media': () => [localMedium],
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries,
      }),
    });

    render(
      <ConfirmProvider>
        <FileManagerPanel tasks={[makeTask()]} drives={[makeDrive()]} notify={notify} />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Dir-001')).toBeInTheDocument();
    expect(screen.getByText(/共 2000 项（文件夹 100，文件 1900）/)).toBeInTheDocument();

    const initialRows = document.querySelectorAll('tbody tr[data-index]');
    expect(initialRows.length).toBeGreaterThan(0);
    expect(initialRows.length).toBeLessThan(60);

    // Scroll down into the .strm entries region and verify visible rows update cleanly
    const scrollContainer = document.querySelector('table')!.parentElement as HTMLDivElement;
    Object.defineProperty(scrollContainer, 'scrollTop', {
      value: 12000,
      writable: true,
      configurable: true,
    });
    fireEvent.scroll(scrollContainer);

    await waitFor(() => {
      expect(screen.queryByText('Dir-001')).not.toBeInTheDocument();
    });
    const scrolledRows = document.querySelectorAll('tbody tr[data-index]');
    expect(scrolledRows.length).toBeGreaterThan(0);
    expect(scrolledRows.length).toBeLessThan(60);

    // Local filter narrows entries and updates footer counts
    const filterInput = screen.getByLabelText('过滤当前目录');
    await user.type(filterInput, 'Show-1899');
    expect(await screen.findByText('Show-1899.strm')).toBeInTheDocument();
    expect(screen.getByText('→ https://media.local/shows/1899.mkv')).toBeInTheDocument();
    expect(screen.getByText(/共 1 项（文件夹 0，文件 1）/)).toBeInTheDocument();
  });

  it('does not re-render unaffected FilePaneRow instances when toggling a single row checkbox', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onActivatePane = vi.fn();
    const onLocationChange = vi.fn();
    const onDragPayloadChange = vi.fn();
    const onAnyPaneShouldReload = vi.fn();
    const onMediaChanged = vi.fn().mockResolvedValue(undefined);
    const noopMeasure = vi.fn();

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });

    const rowRenderCounts: Record<string, number> = {};
    const entries = Array.from({ length: 5 }, (_, i) =>
      makeFmEntry({
        id: `row-${i}`,
        name: `Movie-${i + 1}.mkv`,
        path: `/data/strm/Movie-${i + 1}.mkv`,
        size: (i + 1) * 1024,
      })
    );

    installFetchRouter({
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries,
      }),
    });

    function RowMemoHarness() {
      const ctrl = useFilePaneState({
        paneId: 'left',
        isActivePane: true,
        onActivatePane,
        media: [localMedium],
        tasks: [],
        initialMediumId: localMedium.id,
        compact: false,
        peerLocation: null,
        dragPayload: null,
        onDragPayloadChange,
        reloadSignal: 0,
        onLocationChange,
        onAnyPaneShouldReload,
        onMediaChanged,
        notify,
      });

      const trackedEntries = useMemo(
        () =>
          ctrl.displayedEntries.map(
            (entry) =>
              new Proxy(entry, {
                get(target, prop, receiver) {
                  if (prop === 'size') {
                    rowRenderCounts[target.id] = (rowRenderCounts[target.id] ?? 0) + 1;
                  }
                  return Reflect.get(target, prop, receiver);
                },
              })
          ),
        [ctrl.displayedEntries]
      );

      const showGlobalPath = Boolean(ctrl.globalResults);
      const viewFlags = useMemo(
        () => ({
          compact: false,
          readOnly: ctrl.readOnly,
          isGdrive: ctrl.isGdrive,
          busyAction: ctrl.busyAction,
          showGlobalPath,
        }),
        [ctrl.readOnly, ctrl.isGdrive, ctrl.busyAction, showGlobalPath]
      );

      const handlers = useMemo(
        () => ({
          measureElement: noopMeasure,
          onRowSelect: ctrl.handleRowSelect,
          onOpenEntry: ctrl.handleOpenEntry,
          onStartRename: ctrl.handleStartRename,
          onDeleteEntry: ctrl.handleDelete,
          onOpenRowContextMenu: ctrl.openRowContextMenu,
          onOpenRowContextMenuFromElement: ctrl.openRowContextMenuFromElement,
          onCloseContextMenu: ctrl.closeContextMenu,
          onRowDragStart: ctrl.handleRowDragStart,
          onRowDragEnd: ctrl.handleRowDragEnd,
          onDragOverTarget: ctrl.handleDragOverTarget,
          onClearDropHighlight: ctrl.clearDropHighlightForKey,
          onDropOnTarget: ctrl.handleDropOnTarget,
        }),
        [
          ctrl.handleRowSelect,
          ctrl.handleOpenEntry,
          ctrl.handleStartRename,
          ctrl.handleDelete,
          ctrl.openRowContextMenu,
          ctrl.openRowContextMenuFromElement,
          ctrl.closeContextMenu,
          ctrl.handleRowDragStart,
          ctrl.handleRowDragEnd,
          ctrl.handleDragOverTarget,
          ctrl.clearDropHighlightForKey,
          ctrl.handleDropOnTarget,
        ]
      );

      return (
        <table>
          <tbody>
            {trackedEntries.map((entry, idx) => (
              <FilePaneRow
                key={entry.id}
                idx={idx}
                entry={entry}
                checked={ctrl.selectedIds.has(entry.id)}
                isDropFolder={false}
                isMenuOpen={false}
                viewFlags={viewFlags}
                handlers={handlers}
              />
            ))}
          </tbody>
        </table>
      );
    }

    render(
      <ConfirmProvider>
        <RowMemoHarness />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Movie-1.mkv')).toBeInTheDocument();
    const beforeCounts = { ...rowRenderCounts };
    expect(beforeCounts['row-0']).toBeGreaterThan(0);

    await user.click(screen.getByRole('checkbox', { name: '选择 Movie-1.mkv' }));

    expect(screen.getByRole('checkbox', { name: '选择 Movie-1.mkv' })).toBeChecked();
    expect(rowRenderCounts['row-0']).toBe(beforeCounts['row-0'] + 1);
    expect(rowRenderCounts['row-1']).toBe(beforeCounts['row-1']);
    expect(rowRenderCounts['row-2']).toBe(beforeCounts['row-2']);
    expect(rowRenderCounts['row-3']).toBe(beforeCounts['row-3']);
    expect(rowRenderCounts['row-4']).toBe(beforeCounts['row-4']);
  });

  it('memoizes FileManagerPanel against unrelated parent re-renders when tasks and drives are unchanged', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const tasks = [makeTask()];
    const rawDrives = [makeDrive()];
    let panelRenderReads = 0;
    const trackedDrives = new Proxy(rawDrives, {
      get(target, prop, receiver) {
        if (prop === 'length') {
          panelRenderReads += 1;
        }
        return Reflect.get(target, prop, receiver);
      },
    });
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });

    installFetchRouter({
      'GET /api/fm/media': () => [localMedium],
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries: [makeFmEntry({ id: 'f1', name: 'Matrix.mkv', path: '/data/strm/Matrix.mkv' })],
      }),
    });

    function ParentHarness() {
      const [tick, setTick] = useState(0);
      return (
        <div>
          <button type="button" onClick={() => setTick((n) => n + 1)}>
            unrelated-tick-{tick}
          </button>
          <FileManagerPanel tasks={tasks} drives={trackedDrives} notify={notify} />
        </div>
      );
    }

    render(
      <ConfirmProvider>
        <ParentHarness />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Matrix.mkv')).toBeInTheDocument();
    const baselineReads = panelRenderReads;
    expect(baselineReads).toBeGreaterThan(0);

    await user.click(screen.getByRole('button', { name: 'unrelated-tick-0' }));
    await user.click(screen.getByRole('button', { name: 'unrelated-tick-1' }));

    expect(screen.getByRole('button', { name: 'unrelated-tick-2' })).toBeInTheDocument();
    expect(panelRenderReads).toBe(baselineReads);
  });

  it('renders only one visible FloatingActionDock for the active pane in dual-pane mode and switches on pane focus', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();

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

    const leftEntry = makeFmEntry({
      id: 'gd-file-1',
      name: 'LeftMovie.mkv',
      path: '/LeftMovie.mkv',
    });
    const rightEntryA = makeFmEntry({
      id: 'local-file-1',
      name: 'RightShow01.strm',
      path: '/data/strm/RightShow01.strm',
    });
    const rightEntryB = makeFmEntry({
      id: 'local-file-2',
      name: 'RightShow02.strm',
      path: '/data/strm/RightShow02.strm',
    });

    installFetchRouter({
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
            entries: [leftEntry],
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
          entries: [rightEntryA, rightEntryB],
        };
      },
    });

    render(
      <ConfirmProvider>
        <FileManagerPanel tasks={[makeTask()]} drives={[makeDrive()]} notify={notify} />
      </ConfirmProvider>
    );

    expect(await screen.findByText('LeftMovie.mkv')).toBeInTheDocument();

    // Switch to dual-pane mode
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    expect(await screen.findByText('RightShow01.strm')).toBeInTheDocument();

    // Select 1 item in left pane -> only left pane dock is visible
    await user.click(screen.getByRole('checkbox', { name: '选择 LeftMovie.mkv' }));
    let docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '左侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 1 项');

    // Select 2 items in right pane -> right pane becomes active, only right pane dock is visible
    await user.click(screen.getByRole('checkbox', { name: '选择 RightShow01.strm' }));
    await user.click(screen.getByRole('checkbox', { name: '选择 RightShow02.strm' }));
    docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '右侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 2 项');

    // Activate left pane again -> dock switches back to left pane selection
    await user.click(screen.getByText('LeftMovie.mkv'));
    docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '左侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 1 项');
  });
});
