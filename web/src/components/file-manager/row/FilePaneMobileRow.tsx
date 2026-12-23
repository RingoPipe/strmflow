import { memo } from 'react';
import { MoreVertical } from 'lucide-react';
import { formatBytes } from '../../../utils/format';
import { Checkbox } from '../../ui/FormControls';
import { PathDisplay } from '../../ui/PathDisplay';
import { EntryIcon } from '../EntryIcon';
import { formatUnixTime } from '../fileManagerTypes';
import type { FilePaneRowProps } from './filePaneRowTypes';

export const FilePaneMobileRow = memo(function FilePaneMobileRow({
  idx,
  entry,
  checked,
  isMenuOpen,
  viewFlags,
  handlers,
}: Omit<FilePaneRowProps, 'isDropFolder'>) {
  const { showGlobalPath } = viewFlags;
  const {
    measureElement,
    onRowSelect,
    onOpenEntry,
    onOpenRowContextMenuFromElement,
    onCloseContextMenu,
  } = handlers;

  return (
    <div
      data-index={idx}
      ref={measureElement}
      className={`flex items-center gap-2 px-2.5 py-2.5 transition-colors ${
        checked ? 'sf-row-selected' : 'hover:bg-surface-subtle/50 active:bg-surface-subtle'
      }`}
    >
      <Checkbox
        aria-label={`选择 ${entry.name}`}
        checked={checked}
        onWrapperClick={(e) => e.stopPropagation()}
        onChange={() =>
          onRowSelect(idx, entry, { ctrlKey: false, metaKey: false, shiftKey: false }, true)
        }
        wrapperClassName="-ml-1"
      />
      <div className="flex-1 min-w-0">
        <button
          type="button"
          onClick={() => onOpenEntry(entry)}
          className="flex items-start gap-2.5 w-full min-w-0 text-left py-0.5"
        >
          <span className="mt-0.5 shrink-0" aria-hidden="true">
            <EntryIcon kind={entry.media_kind} isDir={entry.is_dir} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block text-[13.5px] font-medium text-ink-primary break-words leading-snug">
              {entry.name}
            </span>
            <span className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] font-mono text-ink-muted tabular-nums">
              <span>{entry.is_dir ? '文件夹' : formatBytes(entry.size)}</span>
              {entry.modified_time ? <span>{formatUnixTime(entry.modified_time)}</span> : null}
            </span>
          </span>
        </button>
        {showGlobalPath && (
          <div className="mt-0.5 pl-[26px] min-w-0">
            <PathDisplay
              value={entry.path}
              stopPropagation
              className="text-[11px] text-ink-muted"
            />
          </div>
        )}
        {!showGlobalPath && entry.strm_target && (
          <div className="mt-0.5 pl-[26px] min-w-0">
            <PathDisplay
              value={entry.strm_target}
              prefix="→ "
              stopPropagation
              className="text-[11px] text-ink-success"
            />
          </div>
        )}
      </div>
      <button
        type="button"
        data-ctx-menu-trigger="true"
        aria-label={`更多操作 ${entry.name}`}
        aria-haspopup="menu"
        aria-expanded={isMenuOpen}
        onClick={(e) => {
          e.stopPropagation();
          if (isMenuOpen) {
            onCloseContextMenu(true);
          } else {
            onOpenRowContextMenuFromElement(e.currentTarget, idx, entry);
          }
        }}
        className="h-11 w-11 shrink-0 inline-flex items-center justify-center rounded-lg text-ink-muted hover:bg-surface-subtle hover:text-ink-primary active:scale-95 transition-colors"
      >
        <MoreVertical className="h-4 w-4" aria-hidden="true" />
      </button>
    </div>
  );
});
