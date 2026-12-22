import type React from 'react';
import type { FmEntry } from '../../../types/filemanager';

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

export interface FilePaneRowProps {
  idx: number;
  entry: FmEntry;
  checked: boolean;
  isDropFolder: boolean;
  isMenuOpen: boolean;
  viewFlags: FilePaneRowViewFlags;
  handlers: FilePaneRowHandlers;
}
