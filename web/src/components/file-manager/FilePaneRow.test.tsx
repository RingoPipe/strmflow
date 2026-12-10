import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeFmEntry } from '../../test/fixtures';
import { FilePaneRow } from './FilePaneRow';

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
    expect(screen.getByRole('row')).toHaveAttribute('aria-selected', 'true');
    expect(screen.getAllByRole('cell')).toHaveLength(4);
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
    expect(screen.getByRole('row').className).toContain('outline-blue-500');
    expect(screen.getByRole('row')).toHaveAttribute('draggable', 'false');

    const openMoreBtn = screen.getByRole('button', { name: '更多操作 Pilot.mkv' });
    expect(openMoreBtn).toHaveAttribute('aria-expanded', 'true');
    await user.click(openMoreBtn);
    expect(handlers.onCloseContextMenu).toHaveBeenCalledWith(true);
  });
});
