import type { CSSProperties } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import type { ContextMenuState, PaneLocation } from '../fileManagerTypes';

export const CONTEXT_MENU_ITEM_CLS =
  'w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-black/[0.05] dark:hover:bg-white/[0.08] focus:bg-black/[0.05] dark:focus:bg-white/[0.08] data-[highlighted]:bg-black/[0.05] dark:data-[highlighted]:bg-white/[0.08] focus-visible:outline-offset-[-2px] text-left';

export const CONTEXT_MENU_ITEM_BETWEEN_CLS =
  'w-full flex items-center justify-between gap-2 px-3 py-1.5 cursor-pointer hover:bg-black/[0.05] dark:hover:bg-white/[0.08] focus:bg-black/[0.05] dark:focus:bg-white/[0.08] data-[highlighted]:bg-black/[0.05] dark:data-[highlighted]:bg-white/[0.08] focus-visible:outline-offset-[-2px] text-left';

export const CONTEXT_MENU_OPEN_ITEM_CLS =
  'w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-surface-subtle hover:text-ink-primary focus:bg-surface-subtle focus:text-ink-primary data-[highlighted]:bg-surface-subtle data-[highlighted]:text-ink-primary focus-visible:outline-offset-[-2px] text-left';

export const CONTEXT_MENU_SYNC_ITEM_CLS =
  'w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-surface-success focus:bg-surface-success data-[highlighted]:bg-surface-success focus-visible:outline-offset-[-2px] text-ink-success text-left font-medium';

export const CONTEXT_MENU_DANGER_ITEM_CLS =
  'w-full flex items-center justify-between gap-2 px-3 py-1.5 cursor-pointer hover:bg-surface-danger focus:bg-surface-danger data-[highlighted]:bg-surface-danger focus-visible:outline-focus-ring-danger focus-visible:outline-offset-[-2px] text-ink-danger text-left';

export const CONTEXT_MENU_SEPARATOR_CLS = 'my-1 border-t border-border-subtle';

export const CONTEXT_MENU_CONTENT_CLS =
  'z-[90] w-52 rounded-xl border border-border-default surface-elevated shadow-popover py-1.5 text-xs text-ink-primary select-none focus-visible:outline-offset-[-2px] data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out';

export const CONTEXT_MENU_SUBCONTENT_CLS =
  'z-[95] w-64 rounded-xl border border-border-subtle surface-elevated shadow-popover py-1.5 text-xs text-ink-primary';

export function getContextMenuAnchorStyle(x: number, y: number): CSSProperties {
  return {
    position: 'fixed',
    left: x,
    top: y,
    width: 1,
    height: 1,
    pointerEvents: 'none',
  };
}

export function getContextMenuAriaLabel(kind: ContextMenuState['kind']): string {
  return kind === 'item' ? '文件操作菜单' : '目录操作菜单';
}

export function focusFirstEnabledMenuItem(
  container: HTMLElement | null,
  fallbackToContainer = false
): void {
  if (!container) return;
  const firstItem = container.querySelector<HTMLElement>('[role="menuitem"]:not([data-disabled])');
  if (firstItem) {
    firstItem.focus();
  } else if (fallbackToContainer) {
    container.focus();
  }
}

export function isContextMenuTriggerTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(target.closest('[data-ctx-menu-trigger="true"]'));
}

export function resolveDownloadTargets(
  selectedItems: FmEntry[],
  targetEntry: FmEntry
): { targets: FmEntry[]; canDirect: boolean } {
  const targets = selectedItems.length > 0 ? selectedItems : [targetEntry];
  const canDirect = targets.length <= 5 && targets.every((item) => !item.is_dir);
  return { targets, canDirect };
}

export function buildPeerTransferTarget(peerLocation: PaneLocation) {
  return {
    medium: peerLocation.medium,
    drive_id: peerLocation.driveId,
    path: peerLocation.path,
    folder_id: peerLocation.folderId,
  };
}
