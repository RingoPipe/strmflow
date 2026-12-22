import { useEffect, useRef } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import type { ContextMenuState } from './fileManagerTypes';
import { useFilePaneSelectionContext } from './context/filePaneContext';
import { BlankContextMenuItems } from './context-menu/BlankContextMenuItems';
import { ItemContextMenuItems } from './context-menu/ItemContextMenuItems';
import {
  CONTEXT_MENU_CONTENT_CLS,
  focusFirstEnabledMenuItem,
  getContextMenuAnchorStyle,
  getContextMenuAriaLabel,
  isContextMenuTriggerTarget,
} from './context-menu/contextMenuHelpers';

export function FilePaneContextMenu() {
  const { ctxMenu, ctxMenuRef: menuRef, closeContextMenu: onClose } = useFilePaneSelectionContext();

  const lastMenuRef = useRef<ContextMenuState | null>(null);
  if (ctxMenu) {
    lastMenuRef.current = ctxMenu;
  }
  const activeMenu = ctxMenu ?? lastMenuRef.current;

  useEffect(() => {
    if (!ctxMenu) return;
    focusFirstEnabledMenuItem(menuRef.current, true);
  }, [ctxMenu, menuRef]);

  if (!activeMenu) return null;

  return (
    <DropdownMenu.Root
      open={Boolean(ctxMenu)}
      modal={false}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && ctxMenu) {
          onClose(false);
        }
      }}
    >
      <DropdownMenu.Trigger asChild>
        <span aria-hidden="true" style={getContextMenuAnchorStyle(activeMenu.x, activeMenu.y)} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          ref={menuRef}
          side="bottom"
          align="start"
          sideOffset={0}
          collisionPadding={8}
          loop
          aria-label={getContextMenuAriaLabel(activeMenu.kind)}
          aria-labelledby={undefined}
          onFocus={(e) => {
            if (e.target === e.currentTarget) {
              focusFirstEnabledMenuItem(e.currentTarget, false);
            }
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
          }}
          onEscapeKeyDown={(e) => {
            e.preventDefault();
            e.stopPropagation();
            onClose(true);
          }}
          onPointerDownOutside={(e) => {
            if (isContextMenuTriggerTarget(e.target)) {
              e.preventDefault();
              return;
            }
            onClose(false);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Tab') {
              onClose(false);
            }
          }}
          className={CONTEXT_MENU_CONTENT_CLS}
        >
          {activeMenu.kind === 'item' && activeMenu.targetEntry ? (
            <ItemContextMenuItems targetEntry={activeMenu.targetEntry} />
          ) : (
            <BlankContextMenuItems />
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
