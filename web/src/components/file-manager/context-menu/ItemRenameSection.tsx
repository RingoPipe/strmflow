import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { Edit3, Wand2 } from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';
import type { FilePaneModalsSlice } from '../context/filePaneContext';
import { ContextMenuItem } from './ContextMenuItem';
import {
  CONTEXT_MENU_ITEM_BETWEEN_CLS,
  CONTEXT_MENU_ITEM_CLS,
  CONTEXT_MENU_SEPARATOR_CLS,
} from './contextMenuHelpers';

interface ItemRenameSectionProps {
  selectedCount: number;
  targetEntry: FmEntry;
  onClose: (restoreFocus: boolean) => void;
  onStartRename: FilePaneModalsSlice['handleStartRename'];
  onShowBatchRename: () => void;
}

export function ItemRenameSection({
  selectedCount,
  targetEntry,
  onClose,
  onStartRename,
  onShowBatchRename,
}: ItemRenameSectionProps) {
  return (
    <>
      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
      {selectedCount <= 1 && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            onStartRename(targetEntry);
          }}
          className={CONTEXT_MENU_ITEM_BETWEEN_CLS}
        >
          <span className="flex items-center gap-2">
            <Edit3 className="h-3.5 w-3.5" aria-hidden="true" /> 重命名
          </span>
          <span className="text-[10px] text-ink-muted">F2</span>
        </ContextMenuItem>
      )}
      <ContextMenuItem
        onSelect={() => {
          onClose(false);
          onShowBatchRename();
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <Wand2 className="h-3.5 w-3.5 text-ink-secondary" aria-hidden="true" /> 批量重命名...
      </ContextMenuItem>
    </>
  );
}
