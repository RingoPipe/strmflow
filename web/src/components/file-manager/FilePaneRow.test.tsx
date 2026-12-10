import { fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { FmEntry } from '../../types';
import { ScrollableTable } from '../UiPrimitives';
import { FilePaneRow } from './FilePaneRow';

const sampleEntry: FmEntry = {
  id: 'file-1',
  name: 'Movie.2025.mkv',
  path: '/Movies/Movie.2025.mkv',
  parent_id: 'dir-movies',
  is_dir: false,
  size: 1024 * 1024,
  modified_time: 1700000000,
  ext: '.mkv',
  media_kind: 'video',
};

function makeHandlers() {
  return {
    measureElement: vi.fn(),
    onRowSelect: vi.fn(),
    onOpenEntry: vi.fn(),
    onStartRename: vi.fn(),
    onDeleteEntry: vi.fn(async () => {}),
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

describe('FilePaneRow', () => {
  it('omits invalid aria-selected on plain table row, preserves checkbox and keyboard shortcuts, and passes axe audit', async () => {
    const handlers = makeHandlers();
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
});
