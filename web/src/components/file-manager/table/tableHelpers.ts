import type { FmListResp } from '../../../types/filemanager';
import type { ContextMenuState, FmDragPayload } from '../fileManagerTypes';

export type TableDisplayState = 'loading' | 'missing-root' | 'error' | 'empty' | 'rows';

export interface TableDisplayStateInput {
  loading: boolean;
  isMissingRoot: boolean;
  hasActiveMedium: boolean;
  error: string;
  displayedCount: number;
}

export function resolveTableDisplayState({
  loading,
  isMissingRoot,
  hasActiveMedium,
  error,
  displayedCount,
}: TableDisplayStateInput): TableDisplayState {
  if (loading && displayedCount === 0) {
    return 'loading';
  }
  if (isMissingRoot && hasActiveMedium) {
    return 'missing-root';
  }
  if (error && displayedCount === 0) {
    return 'error';
  }
  if (displayedCount === 0) {
    return 'empty';
  }
  return 'rows';
}

export function estimateFilePaneRowSize(isMobile: boolean, hasSubline: boolean): number {
  if (isMobile) {
    return hasSubline ? 80 : 64;
  }
  return hasSubline ? 52 : 40;
}

export function computeVirtualPadding(
  virtualItems: readonly { start: number; end: number }[],
  totalSize: number
): { paddingTop: number; paddingBottom: number } {
  if (virtualItems.length === 0) {
    return { paddingTop: 0, paddingBottom: 0 };
  }
  return {
    paddingTop: virtualItems[0].start,
    paddingBottom: Math.max(0, totalSize - virtualItems[virtualItems.length - 1].end),
  };
}

export function getTableColSpan(compact: boolean): number {
  return compact ? 4 : 5;
}

export function isAllEntriesSelected(displayedCount: number, selectedCount: number): boolean {
  return displayedCount > 0 && selectedCount === displayedCount;
}

export function isEntryContextMenuOpen(ctxMenu: ContextMenuState | null, entryId: string): boolean {
  return ctxMenu?.kind === 'item' && ctxMenu.targetEntry?.id === entryId;
}

export function isExternalPaneDrag(
  listing: FmListResp | null,
  dragPayload: FmDragPayload | null,
  paneId: string
): boolean {
  return Boolean(listing && dragPayload && dragPayload.srcPaneId !== paneId);
}

export function isContextMenuShortcut(ev: { shiftKey: boolean; key: string }): boolean {
  return (ev.shiftKey && ev.key === 'F10') || ev.key === 'ContextMenu';
}

export function getEmptyStateMessage(searchInput: string, variant: 'mobile' | 'desktop'): string {
  if (searchInput.trim()) {
    return '没有匹配的文件或文件夹';
  }
  return variant === 'desktop' ? '当前目录为空（右键可新建文件夹）' : '当前目录为空';
}
