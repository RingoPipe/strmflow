import { memo } from 'react';
import { formatBytes } from '../../utils/format';
import { Checkbox } from '../ui/FormControls';
import { formatUnixTime } from './fileManagerTypes';
import { FilePaneRowActionsCell } from './row/FilePaneRowActionsCell';
import { FilePaneRowNameCell } from './row/FilePaneRowNameCell';
import type { FilePaneRowProps } from './row/filePaneRowTypes';

export type { FilePaneRowHandlers, FilePaneRowViewFlags } from './row/filePaneRowTypes';
export { FilePaneMobileRow } from './row/FilePaneMobileRow';

function hasShiftKey(event: Event): boolean {
  return 'shiftKey' in event && Boolean(event.shiftKey);
}

export const FilePaneRow = memo(function FilePaneRow({
  idx,
  entry,
  checked,
  isDropFolder,
  isMenuOpen,
  viewFlags,
  handlers,
}: FilePaneRowProps) {
  const { compact, readOnly, isGdrive, busyAction, showGlobalPath } = viewFlags;
  const {
    measureElement,
    onRowSelect,
    onOpenEntry,
    onDownloadEntry,
    onStartRename,
    onDeleteEntry,
    onOpenRowContextMenu,
    onOpenRowContextMenuFromElement,
    onCloseContextMenu,
    onRowDragStart,
    onRowDragEnd,
    onDragOverTarget,
    onClearDropHighlight,
    onDropOnTarget,
  } = handlers;
  const rowKey = `dir:${entry.id}`;

  return (
    <tr
      data-index={idx}
      ref={measureElement}
      tabIndex={0}
      draggable={!busyAction}
      onClick={(e) => onRowSelect(idx, entry, e, false)}
      onDoubleClick={() => onOpenEntry(entry)}
      onContextMenu={(e) => onOpenRowContextMenu(e, idx, entry)}
      onKeyDown={(e) => {
        if ((e.shiftKey && e.key === 'F10') || e.key === 'ContextMenu') {
          e.preventDefault();
          e.stopPropagation();
          const trigger = e.target instanceof HTMLElement ? e.target : e.currentTarget;
          onOpenRowContextMenuFromElement(trigger, idx, entry);
          return;
        }
        if (e.target !== e.currentTarget) return;
        if (e.key === 'Enter') {
          e.preventDefault();
          onOpenEntry(entry);
        } else if (e.key === ' ') {
          e.preventDefault();
          onRowSelect(idx, entry, e, true);
        } else if (
          e.key === 'ArrowDown' ||
          e.key === 'ArrowUp' ||
          e.key === 'Home' ||
          e.key === 'End'
        ) {
          const tbody = e.currentTarget.parentElement;
          if (!tbody) return;
          const rows = Array.from(tbody.querySelectorAll<HTMLTableRowElement>('tr[data-index]'));
          const pos = rows.indexOf(e.currentTarget);
          if (pos === -1 || rows.length === 0) return;
          const nextRow =
            e.key === 'ArrowDown'
              ? rows[Math.min(pos + 1, rows.length - 1)]
              : e.key === 'ArrowUp'
                ? rows[Math.max(pos - 1, 0)]
                : e.key === 'Home'
                  ? rows[0]
                  : rows[rows.length - 1];
          if (nextRow && nextRow !== e.currentTarget) {
            e.preventDefault();
            nextRow.focus();
          }
        }
      }}
      onDragStart={(e) => onRowDragStart(e, idx, entry)}
      onDragEnd={onRowDragEnd}
      onDragOver={(e) => {
        if (entry.is_dir) {
          onDragOverTarget(e, rowKey, entry.path, entry.id);
        }
      }}
      onDragLeave={(e) => {
        if (
          entry.is_dir &&
          !(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))
        ) {
          onClearDropHighlight(rowKey);
        }
      }}
      onDrop={(e) => {
        if (entry.is_dir) {
          onDropOnTarget(e, entry.path, entry.id);
        }
      }}
      className={`group/row cursor-pointer border-b border-border-subtle transition-colors duration-100 focus-visible:outline-offset-[-2px] ${
        isDropFolder
          ? 'bg-surface-success outline outline-2 -outline-offset-2 outline-emerald-500/60'
          : checked
            ? 'sf-row-selected'
            : 'hover:bg-surface-subtle/55'
      }`}
    >
      <td
        className="px-0 lg:px-2 py-0 lg:py-1.5 align-middle text-center"
        onClick={(e) => {
          e.stopPropagation();
          if (e.target === e.currentTarget) {
            onRowSelect(idx, entry, e, true);
          }
        }}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <Checkbox
          aria-label={`选择 ${entry.name}`}
          checked={checked}
          onWrapperClick={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
          onChange={(e) => {
            onRowSelect(
              idx,
              entry,
              {
                ctrlKey: false,
                metaKey: false,
                shiftKey: hasShiftKey(e.nativeEvent),
              },
              true
            );
          }}
          className="cursor-pointer"
        />
      </td>
      <FilePaneRowNameCell entry={entry} checked={checked} showGlobalPath={showGlobalPath} />
      <td className="px-3 py-2 align-middle text-right font-mono text-xs text-ink-muted whitespace-nowrap tabular-nums">
        {entry.is_dir ? '-' : formatBytes(entry.size)}
      </td>
      {!compact && (
        <td className="px-4 py-2 align-middle text-center font-mono text-[11px] text-ink-muted whitespace-nowrap tabular-nums">
          {formatUnixTime(entry.modified_time)}
        </td>
      )}
      <FilePaneRowActionsCell
        idx={idx}
        entry={entry}
        isMenuOpen={isMenuOpen}
        readOnly={readOnly}
        isGdrive={isGdrive}
        busyAction={busyAction}
        onOpenEntry={onOpenEntry}
        onDownloadEntry={onDownloadEntry}
        onStartRename={onStartRename}
        onDeleteEntry={onDeleteEntry}
        onOpenRowContextMenuFromElement={onOpenRowContextMenuFromElement}
        onCloseContextMenu={onCloseContextMenu}
      />
    </tr>
  );
});
