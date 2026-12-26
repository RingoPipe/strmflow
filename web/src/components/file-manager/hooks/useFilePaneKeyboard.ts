import type React from 'react';
import { useEffect } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import type { ContextMenuState } from '../fileManagerTypes';

export function useFilePaneKeyboard({
  isActivePane,
  anyModalOpen,
  displayedEntries,
  readOnly,
  selectedItems,
  selectedIdsSize,
  busyAction,
  ctxMenu,
  anchorIdxRef,
  setSelectedIds,
  setRenameTarget,
  setRenameDraft,
  setRenameError,
  closeContextMenu,
  handleDelete,
}: {
  isActivePane: boolean;
  anyModalOpen: boolean;
  displayedEntries: FmEntry[];
  readOnly: boolean;
  selectedItems: FmEntry[];
  selectedIdsSize: number;
  busyAction: boolean;
  ctxMenu: ContextMenuState | null;
  anchorIdxRef: React.MutableRefObject<number | null>;
  setSelectedIds: React.Dispatch<React.SetStateAction<Set<string>>>;
  setRenameTarget: React.Dispatch<React.SetStateAction<FmEntry | null>>;
  setRenameDraft: React.Dispatch<React.SetStateAction<string>>;
  setRenameError?: React.Dispatch<React.SetStateAction<string>>;
  closeContextMenu: (restoreFocus?: boolean) => void;
  handleDelete: (items: FmEntry[]) => Promise<void>;
}) {
  useEffect(() => {
    if (!isActivePane || anyModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const { target } = e;
      if (
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement ||
        (target instanceof HTMLInputElement && target.type !== 'checkbox') ||
        (target instanceof HTMLElement && target.isContentEditable)
      ) {
        return;
      }

      if (e.key === 'Escape') {
        if (ctxMenu) closeContextMenu(true);
        else if (selectedIdsSize > 0) {
          setSelectedIds(new Set());
          anchorIdxRef.current = null;
        }
        return;
      }

      if (ctxMenu) return;

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        setSelectedIds(new Set(displayedEntries.map((x) => x.id)));
        anchorIdxRef.current = displayedEntries.length > 0 ? 0 : null;
      } else if (e.key === 'F2' && !readOnly && selectedItems.length === 1) {
        e.preventDefault();
        setRenameTarget(selectedItems[0]);
        setRenameDraft(selectedItems[0].name);
        setRenameError?.('');
      } else if (e.key === 'Delete' && !readOnly && selectedItems.length > 0 && !busyAction) {
        e.preventDefault();
        void handleDelete(selectedItems);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    isActivePane,
    anyModalOpen,
    displayedEntries,
    readOnly,
    selectedItems,
    selectedIdsSize,
    busyAction,
    ctxMenu,
    anchorIdxRef,
    setSelectedIds,
    setRenameTarget,
    setRenameDraft,
    setRenameError,
    closeContextMenu,
    handleDelete,
  ]);
}
