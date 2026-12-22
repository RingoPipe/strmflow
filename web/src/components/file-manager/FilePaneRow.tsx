import React, { memo } from 'react';
import { Download, Edit3, Eye, FolderOpen, MoreVertical, Trash2 } from 'lucide-react';
import type { FmEntry } from '../../types/filemanager';
import { formatBytes } from '../../utils/format';
import { Checkbox } from '../ui/FormControls';
import { PathDisplay } from '../ui/PathDisplay';
import { EntryIcon } from './EntryIcon';
import { formatUnixTime } from './fileManagerTypes';

export interface FilePaneRowViewFlags {
  compact: boolean;
  readOnly: boolean;
  isGdrive: boolean;
  busyAction: boolean;
  showGlobalPath: boolean;
}

export interface FilePaneRowHandlers {
  measureElement: (node: HTMLElement | null) => void;
  onRowSelect: (
    idx: number,
    entry: FmEntry,
    ev: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
    fromCheckbox?: boolean
  ) => void;
  onOpenEntry: (entry: FmEntry) => void;
  onDownloadEntry?: (entry: FmEntry) => void;
  onStartRename: (entry: FmEntry) => void;
  onDeleteEntry: (items: FmEntry[]) => Promise<void>;
  onOpenRowContextMenu: (e: React.MouseEvent, idx: number, entry: FmEntry) => void;
  onOpenRowContextMenuFromElement: (anchorEl: HTMLElement, idx: number, entry: FmEntry) => void;
  onCloseContextMenu: (restoreFocus?: boolean) => void;
  onRowDragStart: (e: React.DragEvent, idx: number, entry: FmEntry) => void;
  onRowDragEnd: () => void;
  onDragOverTarget: (
    e: React.DragEvent,
    targetKey: string,
    targetPath: string,
    targetFolderId: string
  ) => void;
  onClearDropHighlight: (targetKey: string) => void;
  onDropOnTarget: (e: React.DragEvent, targetPath: string, targetFolderId: string) => void;
}

interface FilePaneRowProps {
  idx: number;
  entry: FmEntry;
  checked: boolean;
  isDropFolder: boolean;
  isMenuOpen: boolean;
  viewFlags: FilePaneRowViewFlags;
  handlers: FilePaneRowHandlers;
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
        if (entry.is_dir && !e.currentTarget.contains(e.relatedTarget as Node)) {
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
            const nativeEv = e.nativeEvent as MouseEvent | KeyboardEvent;
            onRowSelect(
              idx,
              entry,
              {
                ctrlKey: false,
                metaKey: false,
                shiftKey: Boolean('shiftKey' in nativeEv && nativeEv.shiftKey),
              },
              true
            );
          }}
          className="cursor-pointer"
        />
      </td>
      <td className="px-2 py-2 align-middle min-w-0 overflow-hidden">
        <div className="flex items-start gap-2 text-left min-w-0 w-full">
          <span className="mt-0.5 shrink-0" aria-hidden="true">
            <EntryIcon kind={entry.media_kind} isDir={entry.is_dir} />
          </span>
          <span className="min-w-0 flex-1 overflow-hidden">
            <span className="block min-w-0">
              <PathDisplay
                value={entry.name}
                mono={false}
                pinOnClick={false}
                className={`font-medium transition-colors ${
                  checked
                    ? 'text-ink-primary'
                    : 'text-ink-primary/90 group-hover/row:text-ink-primary'
                }`}
              />
            </span>
            {showGlobalPath && (
              <span className="block min-w-0">
                <PathDisplay
                  value={entry.path}
                  stopPropagation
                  className="text-[11px] text-ink-muted"
                />
              </span>
            )}
            {!showGlobalPath && entry.strm_target && (
              <span className="block min-w-0">
                <PathDisplay
                  value={entry.strm_target}
                  prefix="→ "
                  stopPropagation
                  className="text-[11px] text-ink-success"
                />
              </span>
            )}
          </span>
        </div>
      </td>
      <td className="px-3 py-2 align-middle text-right font-mono text-xs text-ink-muted whitespace-nowrap tabular-nums">
        {entry.is_dir ? '-' : formatBytes(entry.size)}
      </td>
      {!compact && (
        <td className="px-4 py-2 align-middle text-center font-mono text-[11px] text-ink-muted whitespace-nowrap tabular-nums">
          {formatUnixTime(entry.modified_time)}
        </td>
      )}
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
                onClick={() => void onDeleteEntry([entry])}
                title={isGdrive ? '移入回收站 (Del)' : '删除 (Del)'}
                aria-label={isGdrive ? `将 ${entry.name} 移入回收站` : `删除 ${entry.name}`}
                className="h-7 w-7 inline-flex items-center justify-center rounded-md border border-transparent hover:border-border-danger hover:bg-surface-danger text-ink-muted hover:text-ink-danger focus-visible:outline-focus-ring-danger transition-colors"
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
    </tr>
  );
});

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
