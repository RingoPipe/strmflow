import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeFmEntry } from '../../test/fixtures';
import { ScrollableTable } from '../ui/ScrollableTable';
import { FilePaneMobileRow, FilePaneRow } from './FilePaneRow';

function makeHandlers() {
  return {
    measureElement: vi.fn(),
    onRowSelect: vi.fn(),
    onOpenEntry: vi.fn(),
    onStartRename: vi.fn(),
    onDeleteEntry: vi.fn().mockResolvedValue(undefined),
    onOpenRowContextMenu: vi.fn(),
    onOpenRowContextMenuFromElement: vi.fn(),
    onCloseContextMenu: vi.fn(),
    onRowDragStart: vi.fn(),
    onRowDragEnd: vi.fn(),
    onDragOverTarget: vi.fn(),
    onClearDropHighlight: vi.fn(),
    onDropOnTarget: vi.fn(),
  };
}

function renderRow(props: Partial<React.ComponentProps<typeof FilePaneRow>> = {}) {
  const entry = props.entry ?? makeFmEntry();
  const handlers = props.handlers ?? makeHandlers();
  const viewFlags = props.viewFlags ?? {
    compact: false,
    readOnly: false,
    isGdrive: false,
    busyAction: false,
    showGlobalPath: false,
  };

  const utils = render(
    <table>
      <tbody>
        <FilePaneRow
          idx={props.idx ?? 0}
          entry={entry}
          checked={props.checked ?? false}
          isDropFolder={props.isDropFolder ?? false}
          isMenuOpen={props.isMenuOpen ?? false}
          viewFlags={viewFlags}
          handlers={handlers}
        />
      </tbody>
    </table>
  );

  return { ...utils, entry, handlers, viewFlags };
}

describe('FilePaneRow', () => {
  it('renders file metadata, strm target, global path, and compact column hiding', () => {
    const strmEntry = makeFmEntry({
      id: 'strm-1',
      name: 'Inception.strm',
      path: '/data/strm/Movies/Inception.strm',
      size: 2048,
      media_kind: 'strm',
      strm_target: 'http://127.0.0.1:19798/d/Movies/Inception.mkv',
    });

    const { rerender, handlers } = renderRow({ entry: strmEntry });

    expect(screen.getByText('Inception.strm')).toBeInTheDocument();
    expect(screen.getByText('→ http://127.0.0.1:19798/d/Movies/Inception.mkv')).toBeInTheDocument();
    expect(screen.getByText('2.0 KB')).toBeInTheDocument();

    // showGlobalPath shows full path instead of strm_target; compact hides modified_time column
    rerender(
      <table>
        <tbody>
          <FilePaneRow
            idx={0}
            entry={strmEntry}
            checked={true}
            isDropFolder={false}
            isMenuOpen={false}
            viewFlags={{
              compact: true,
              readOnly: false,
              isGdrive: false,
              busyAction: false,
              showGlobalPath: true,
            }}
            handlers={handlers}
          />
        </tbody>
      </table>
    );

    expect(screen.getByText('/data/strm/Movies/Inception.strm')).toBeInTheDocument();
    expect(
      screen.queryByText('→ http://127.0.0.1:19798/d/Movies/Inception.mkv')
    ).not.toBeInTheDocument();
    expect(screen.getByRole('row')).not.toHaveAttribute('aria-selected');
    expect(screen.getByRole('checkbox', { name: '选择 Inception.strm' })).toBeChecked();
    expect(screen.getAllByRole('cell')).toHaveLength(4);
  });

  it('omits invalid aria-selected on plain table row, preserves checkbox and keyboard shortcuts, and passes axe audit', async () => {
    const handlers = makeHandlers();
    const sampleEntry = makeFmEntry({
      id: 'file-1',
      name: 'Movie.2025.mkv',
      path: '/Movies/Movie.2025.mkv',
      parent_id: 'dir-movies',
      is_dir: false,
      size: 1024 * 1024,
      modified_time: 1700000000,
      ext: '.mkv',
      media_kind: 'video',
    });

    const { container } = render(
      <ScrollableTable label="文件列表">
        <thead>
          <tr>
            <th scope="col">选择</th>
            <th scope="col">名称</th>
            <th scope="col">大小</th>
            <th scope="col">修改时间</th>
            <th scope="col">操作</th>
          </tr>
        </thead>
        <tbody>
          <FilePaneRow
            idx={0}
            entry={sampleEntry}
            checked={true}
            isDropFolder={false}
            isMenuOpen={false}
            viewFlags={{
              compact: false,
              readOnly: false,
              isGdrive: false,
              busyAction: false,
              showGlobalPath: false,
            }}
            handlers={handlers}
          />
        </tbody>
      </ScrollableTable>
    );

    const row = container.querySelector('tbody tr');
    expect(row).not.toBeNull();
    expect(row).not.toHaveAttribute('aria-selected');

    const checkbox = screen.getByRole('checkbox', { name: '选择 Movie.2025.mkv' });
    expect(checkbox).toBeChecked();

    fireEvent.keyDown(row!, { key: 'Enter' });
    expect(handlers.onOpenEntry).toHaveBeenCalledWith(sampleEntry);

    fireEvent.keyDown(row!, { key: ' ' });
    expect(handlers.onRowSelect).toHaveBeenCalledWith(0, sampleEntry, expect.anything(), true);

    fireEvent.keyDown(row!, { key: 'F10', shiftKey: true });
    expect(handlers.onOpenRowContextMenuFromElement).toHaveBeenCalled();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles row selection, checkbox toggle, double-click open, and keyboard shortcuts', async () => {
    const user = userEvent.setup();
    const dirEntry = makeFmEntry({
      id: 'dir-movies',
      name: 'Movies',
      path: '/data/strm/Movies',
      is_dir: true,
      media_kind: 'dir',
      size: 0,
    });

    const { handlers } = renderRow({ idx: 3, entry: dirEntry });
    const row = screen.getByRole('row');

    expect(handlers.measureElement).toHaveBeenCalledWith(row);
    expect(screen.getByText('-')).toBeInTheDocument();

    // Click row -> onRowSelect with fromCheckbox=false
    await user.click(row);
    expect(handlers.onRowSelect).toHaveBeenCalledWith(3, dirEntry, expect.any(Object), false);

    // Double-click row -> onOpenEntry
    await user.dblClick(row);
    expect(handlers.onOpenEntry).toHaveBeenCalledWith(dirEntry);

    // Checkbox click -> onRowSelect with fromCheckbox=true
    const checkbox = screen.getByRole('checkbox', { name: '选择 Movies' });
    await user.click(checkbox);
    expect(handlers.onRowSelect).toHaveBeenLastCalledWith(
      3,
      dirEntry,
      { ctrlKey: false, metaKey: false, shiftKey: false },
      true
    );

    // Keyboard shortcuts on focused row: Enter opens, Space selects, Shift+F10 opens context menu
    fireEvent.keyDown(row, { key: 'Enter' });
    expect(handlers.onOpenEntry).toHaveBeenCalledTimes(2);

    fireEvent.keyDown(row, { key: ' ' });
    expect(handlers.onRowSelect).toHaveBeenLastCalledWith(3, dirEntry, expect.any(Object), true);

    fireEvent.keyDown(row, { key: 'F10', shiftKey: true });
    expect(handlers.onOpenRowContextMenuFromElement).toHaveBeenCalledWith(row, 3, dirEntry);
  });

  it('wires row action buttons, respects readOnly/isGdrive flags, and toggles context menu button', async () => {
    const user = userEvent.setup();
    const entry = makeFmEntry({ id: 'vid-1', name: 'Pilot.mkv' });

    const { handlers, rerender } = renderRow({
      idx: 1,
      entry,
      isMenuOpen: false,
      viewFlags: {
        compact: false,
        readOnly: false,
        isGdrive: true,
        busyAction: false,
        showGlobalPath: false,
      },
    });

    await user.click(screen.getByRole('button', { name: '预览或编辑 Pilot.mkv' }));
    expect(handlers.onOpenEntry).toHaveBeenCalledWith(entry);

    await user.click(screen.getByRole('button', { name: '重命名 Pilot.mkv' }));
    expect(handlers.onStartRename).toHaveBeenCalledWith(entry);

    await user.click(screen.getByRole('button', { name: '将 Pilot.mkv 移入回收站' }));
    expect(handlers.onDeleteEntry).toHaveBeenCalledWith([entry]);

    const moreBtn = screen.getByRole('button', { name: '更多操作 Pilot.mkv' });
    expect(moreBtn).toHaveAttribute('aria-expanded', 'false');
    await user.click(moreBtn);
    expect(handlers.onOpenRowContextMenuFromElement).toHaveBeenCalledWith(moreBtn, 1, entry);

    // When readOnly=true and isMenuOpen=true, rename/delete are hidden and clicking more closes menu
    rerender(
      <table>
        <tbody>
          <FilePaneRow
            idx={1}
            entry={entry}
            checked={false}
            isDropFolder={true}
            isMenuOpen={true}
            viewFlags={{
              compact: false,
              readOnly: true,
              isGdrive: false,
              busyAction: true,
              showGlobalPath: false,
            }}
            handlers={handlers}
          />
        </tbody>
      </table>
    );

    expect(screen.queryByRole('button', { name: '重命名 Pilot.mkv' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /删除 Pilot\.mkv/ })).not.toBeInTheDocument();
    expect(screen.getByRole('row').className).toContain('outline-emerald-500/60');
    expect(screen.getByRole('row')).toHaveAttribute('draggable', 'false');

    const openMoreBtn = screen.getByRole('button', { name: '更多操作 Pilot.mkv' });
    expect(openMoreBtn).toHaveAttribute('aria-expanded', 'true');
    await user.click(openMoreBtn);
    expect(handlers.onCloseContextMenu).toHaveBeenCalledWith(true);
  });

  it('reveals full long CJK names via PathDisplay on desktop and isolates mobile disclosure taps from onOpenEntry', async () => {
    const user = userEvent.setup();
    const longName =
      '[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p HEVC-10bit] - S01E27 [CHS_JPN].strm';
    const longPath = `/番剧/2025春季新番/${longName}`;
    const longTarget =
      'http://127.0.0.1:19798/d/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].mkv';
    const longEntry = makeFmEntry({
      id: 'cjk-1',
      name: longName,
      path: longPath,
      media_kind: 'strm',
      strm_target: longTarget,
    });

    const { handlers: desktopHandlers } = renderRow({
      entry: longEntry,
      viewFlags: {
        compact: false,
        readOnly: false,
        isGdrive: false,
        busyAction: false,
        showGlobalPath: false,
      },
    });

    const desktopNameTrigger = screen.getByRole('button', { name: longName });
    expect(desktopNameTrigger.querySelector('[data-path-tail]')?.textContent).toContain('S01E27');
    await user.hover(desktopNameTrigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longName);

    await user.click(desktopNameTrigger);
    expect(desktopHandlers.onRowSelect).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    const desktopTargetTrigger = screen.getByRole('button', { name: longTarget });
    await user.click(desktopTargetTrigger);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longTarget);
    expect(desktopHandlers.onRowSelect).toHaveBeenCalledTimes(1);

    fireEvent.doubleClick(desktopTargetTrigger);
    expect(desktopHandlers.onOpenEntry).not.toHaveBeenCalled();

    const mobileHandlers = makeHandlers();
    const { rerender: rerenderMobile } = render(
      <FilePaneMobileRow
        idx={0}
        entry={longEntry}
        checked={false}
        isMenuOpen={false}
        viewFlags={{
          compact: false,
          readOnly: false,
          isGdrive: false,
          busyAction: false,
          showGlobalPath: false,
        }}
        handlers={mobileHandlers}
      />
    );

    const strmTargetTrigger = screen.getAllByRole('button', { name: longTarget })[1];
    await user.click(strmTargetTrigger);
    expect(mobileHandlers.onOpenEntry).not.toHaveBeenCalled();

    rerenderMobile(
      <FilePaneMobileRow
        idx={0}
        entry={longEntry}
        checked={false}
        isMenuOpen={false}
        viewFlags={{
          compact: false,
          readOnly: false,
          isGdrive: false,
          busyAction: false,
          showGlobalPath: true,
        }}
        handlers={mobileHandlers}
      />
    );

    const globalPathTrigger = screen.getByRole('button', { name: longPath });
    await user.click(globalPathTrigger);
    expect(mobileHandlers.onOpenEntry).not.toHaveBeenCalled();
  });

  it('wires optional download button, directory drag-and-drop events, and mobile row controls', async () => {
    const user = userEvent.setup();
    const dirEntry = makeFmEntry({
      id: 'dir-1',
      name: 'Shows',
      path: '/data/Shows',
      is_dir: true,
      media_kind: 'dir',
      size: 0,
      modified_time: 1700000000,
    });
    const onDownloadEntry = vi.fn();
    const handlers = { ...makeHandlers(), onDownloadEntry };

    const { unmount } = renderRow({ idx: 2, entry: dirEntry, handlers });

    const downloadBtn = screen.getByRole('button', { name: '打包下载文件夹 Shows' });
    await user.click(downloadBtn);
    expect(onDownloadEntry).toHaveBeenCalledWith(dirEntry);

    const row = screen.getByRole('row');
    fireEvent.dragStart(row);
    expect(handlers.onRowDragStart).toHaveBeenCalledWith(expect.anything(), 2, dirEntry);

    fireEvent.dragOver(row);
    expect(handlers.onDragOverTarget).toHaveBeenCalledWith(
      expect.anything(),
      'dir:dir-1',
      '/data/Shows',
      'dir-1'
    );

    fireEvent.dragLeave(row, { relatedTarget: document.body });
    expect(handlers.onClearDropHighlight).toHaveBeenCalledWith('dir:dir-1');

    fireEvent.drop(row);
    expect(handlers.onDropOnTarget).toHaveBeenCalledWith(expect.anything(), '/data/Shows', 'dir-1');

    fireEvent.dragEnd(row);
    expect(handlers.onRowDragEnd).toHaveBeenCalled();

    unmount();

    const mobileHandlers = makeHandlers();
    const { rerender: rerenderMobile } = render(
      <FilePaneMobileRow
        idx={4}
        entry={dirEntry}
        checked={false}
        isMenuOpen={false}
        viewFlags={{
          compact: false,
          readOnly: false,
          isGdrive: false,
          busyAction: false,
          showGlobalPath: false,
        }}
        handlers={mobileHandlers}
      />
    );

    await user.click(screen.getByRole('checkbox', { name: '选择 Shows' }));
    expect(mobileHandlers.onRowSelect).toHaveBeenCalledWith(
      4,
      dirEntry,
      { ctrlKey: false, metaKey: false, shiftKey: false },
      true
    );

    await user.click(screen.getByRole('button', { name: /Shows 文件夹/ }));
    expect(mobileHandlers.onOpenEntry).toHaveBeenCalledWith(dirEntry);

    const mobileMoreBtn = screen.getByRole('button', { name: '更多操作 Shows' });
    await user.click(mobileMoreBtn);
    expect(mobileHandlers.onOpenRowContextMenuFromElement).toHaveBeenCalledWith(
      mobileMoreBtn,
      4,
      dirEntry
    );

    rerenderMobile(
      <FilePaneMobileRow
        idx={4}
        entry={dirEntry}
        checked={true}
        isMenuOpen={true}
        viewFlags={{
          compact: false,
          readOnly: false,
          isGdrive: false,
          busyAction: false,
          showGlobalPath: false,
        }}
        handlers={mobileHandlers}
      />
    );

    await user.click(screen.getByRole('button', { name: '更多操作 Shows' }));
    expect(mobileHandlers.onCloseContextMenu).toHaveBeenCalledWith(true);
  });

  it('toggles selection when clicking the checkbox cell background and keeps drop highlight on internal dragLeave', () => {
    const dirEntry = makeFmEntry({
      id: 'dir-cjk',
      name: '番剧合集',
      path: '/媒体库/番剧合集',
      is_dir: true,
      media_kind: 'dir',
    });
    const handlers = makeHandlers();
    renderRow({ idx: 1, entry: dirEntry, handlers });

    const row = screen.getByRole('row');
    const checkboxCell = row.querySelector('td');
    expect(checkboxCell).not.toBeNull();
    fireEvent.click(checkboxCell!);
    expect(handlers.onRowSelect).toHaveBeenCalledWith(1, dirEntry, expect.anything(), true);

    // Dragging between child nodes within the same directory row should not clear highlight
    fireEvent(row, new MouseEvent('dragleave', { bubbles: true, relatedTarget: checkboxCell }));
    expect(handlers.onClearDropHighlight).not.toHaveBeenCalled();

    // ContextMenu key opens row context menu from the focused row
    fireEvent.keyDown(row, { key: 'ContextMenu' });
    expect(handlers.onOpenRowContextMenuFromElement).toHaveBeenCalledWith(row, 1, dirEntry);
  });

  it('navigates focus across rows with ArrowDown, ArrowUp, Home, and End and disables delete while busy', () => {
    const handlers = makeHandlers();
    const entries = [
      makeFmEntry({ id: 'r0', name: 'Alpha.mkv', path: '/data/strm/Alpha.mkv' }),
      makeFmEntry({ id: 'r1', name: 'Beta.mkv', path: '/data/strm/Beta.mkv' }),
      makeFmEntry({ id: 'r2', name: 'Gamma.mkv', path: '/data/strm/Gamma.mkv' }),
    ];

    render(
      <table>
        <tbody>
          {entries.map((entry, idx) => (
            <FilePaneRow
              key={entry.id}
              idx={idx}
              entry={entry}
              checked={false}
              isDropFolder={false}
              isMenuOpen={false}
              viewFlags={{
                compact: false,
                readOnly: false,
                isGdrive: false,
                busyAction: true,
                showGlobalPath: false,
              }}
              handlers={handlers}
            />
          ))}
        </tbody>
      </table>
    );

    expect(screen.getByRole('button', { name: '删除 Alpha.mkv' })).toBeDisabled();

    const rows = screen.getAllByRole('row');
    rows[0].focus();
    expect(rows[0]).toHaveFocus();

    fireEvent.keyDown(rows[0], { key: 'ArrowDown' });
    expect(rows[1]).toHaveFocus();

    fireEvent.keyDown(rows[1], { key: 'End' });
    expect(rows[2]).toHaveFocus();

    fireEvent.keyDown(rows[2], { key: 'ArrowUp' });
    expect(rows[1]).toHaveFocus();

    fireEvent.keyDown(rows[1], { key: 'Home' });
    expect(rows[0]).toHaveFocus();
  });
});
