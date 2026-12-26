import { Download, Edit3, Eye, FolderOpen, MoreVertical, Trash2 } from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';

interface FilePaneRowActionsCellProps {
  idx: number;
  entry: FmEntry;
  isMenuOpen: boolean;
  readOnly: boolean;
  isGdrive: boolean;
  busyAction: boolean;
  onOpenEntry: (entry: FmEntry) => void;
  onDownloadEntry?: (entry: FmEntry) => void;
  onStartRename: (entry: FmEntry) => void;
  onDeleteEntry: (items: FmEntry[]) => Promise<void>;
  onOpenRowContextMenuFromElement: (anchorEl: HTMLElement, idx: number, entry: FmEntry) => void;
  onCloseContextMenu: (restoreFocus?: boolean) => void;
}

export function FilePaneRowActionsCell({
  idx,
  entry,
  isMenuOpen,
  readOnly,
  isGdrive,
  busyAction,
  onOpenEntry,
  onDownloadEntry,
  onStartRename,
  onDeleteEntry,
  onOpenRowContextMenuFromElement,
  onCloseContextMenu,
}: FilePaneRowActionsCellProps) {
  return (
    <td
      className="px-3 py-2 align-middle text-center whitespace-nowrap"
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <div className="inline-flex items-center justify-center gap-0.5 rounded-lg px-1 py-0.5 transition-opacity opacity-70 group-hover/row:opacity-100 focus-within:opacity-100">
        <button
          type="button"
          onClick={() => onOpenEntry(entry)}
          title={entry.is_dir ? '进入文件夹' : '预览 / 编辑'}
          aria-label={entry.is_dir ? `进入文件夹 ${entry.name}` : `预览或编辑 ${entry.name}`}
          className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-ink-muted hover:text-ink-primary transition-colors"
        >
          {entry.is_dir ? (
            <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
          ) : (
            <Eye className="h-3.5 w-3.5" aria-hidden="true" />
          )}
        </button>
        {onDownloadEntry && (
          <button
            type="button"
            disabled={busyAction}
            onClick={() => onDownloadEntry(entry)}
            title={entry.is_dir ? '打包下载文件夹 (.zip)' : '下载文件'}
            aria-label={entry.is_dir ? `打包下载文件夹 ${entry.name}` : `下载 ${entry.name}`}
            className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-ink-muted hover:text-ink-primary transition-colors disabled:opacity-40"
          >
            <Download className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
        {!readOnly && (
          <>
            <button
              type="button"
              onClick={() => onStartRename(entry)}
              title="重命名 (F2)"
              aria-label={`重命名 ${entry.name}`}
              className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-ink-muted hover:text-ink-primary transition-colors"
            >
              <Edit3 className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              disabled={busyAction}
              onClick={() => void onDeleteEntry([entry])}
              title={isGdrive ? '移入回收站 (Del)' : '删除 (Del)'}
              aria-label={isGdrive ? `将 ${entry.name} 移入回收站` : `删除 ${entry.name}`}
              className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-danger hover:bg-surface-danger text-ink-muted hover:text-ink-danger focus-visible:outline-focus-ring-danger transition-colors disabled:opacity-40"
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </>
        )}
        <span aria-hidden="true" className="mx-0.5 h-3.5 w-px bg-border-subtle/80" />
        <button
          type="button"
          data-ctx-menu-trigger="true"
          aria-label={`更多操作 ${entry.name}`}
          title="更多操作 (Shift+F10)"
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
          className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-ink-muted hover:text-ink-primary transition-colors"
        >
          <MoreVertical className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </td>
  );
}
