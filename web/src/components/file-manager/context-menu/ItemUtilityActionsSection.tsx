import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { ClipboardCopy, RefreshCw, Trash2 } from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';
import type { FilePaneModalsSlice, FilePaneNavigationSlice } from '../context/filePaneContext';
import { ContextMenuItem } from './ContextMenuItem';
import {
  CONTEXT_MENU_DANGER_ITEM_CLS,
  CONTEXT_MENU_ITEM_CLS,
  CONTEXT_MENU_SEPARATOR_CLS,
} from './contextMenuHelpers';

interface ItemUtilityActionsSectionProps {
  readOnly: boolean;
  isGdrive: boolean;
  busyAction: boolean;
  selectedItems: FmEntry[];
  targetEntry: FmEntry;
  onClose: (restoreFocus: boolean) => void;
  onNotifyRefresh: FilePaneNavigationSlice['handleNotifyRefresh'];
  onCopyPath: FilePaneModalsSlice['handleCopyPath'];
  onDelete: FilePaneModalsSlice['handleDelete'];
}

export function ItemUtilityActionsSection({
  readOnly,
  isGdrive,
  busyAction,
  selectedItems,
  targetEntry,
  onClose,
  onNotifyRefresh,
  onCopyPath,
  onDelete,
}: ItemUtilityActionsSectionProps) {
  return (
    <>
      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />

      {isGdrive ? (
        <ContextMenuItem
          disabled={busyAction}
          onSelect={() => {
            const paths = (selectedItems.length > 0 ? selectedItems : [targetEntry]).map(
              (i) => i.path
            );
            onClose(true);
            void onNotifyRefresh(true, false, paths);
          }}
          className={`${CONTEXT_MENU_ITEM_CLS} data-[disabled]:opacity-45 data-[disabled]:cursor-not-allowed`}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Rclone 缓存
        </ContextMenuItem>
      ) : (
        <ContextMenuItem
          disabled={busyAction}
          onSelect={() => {
            const paths = (selectedItems.length > 0 ? selectedItems : [targetEntry]).map(
              (i) => i.path
            );
            onClose(true);
            void onNotifyRefresh(false, true, paths);
          }}
          className={`${CONTEXT_MENU_ITEM_CLS} data-[disabled]:opacity-45 data-[disabled]:cursor-not-allowed`}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Emby 媒体库
        </ContextMenuItem>
      )}

      <ContextMenuItem
        onSelect={() => {
          onClose(true);
          void onCopyPath(targetEntry.path);
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" /> 复制路径
      </ContextMenuItem>

      {!readOnly && (
        <>
          <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
          <ContextMenuItem
            disabled={busyAction}
            onSelect={() => {
              const batch = selectedItems.length > 0 ? [...selectedItems] : [targetEntry];
              onClose(false);
              void onDelete(batch);
            }}
            className={`${CONTEXT_MENU_DANGER_ITEM_CLS} data-[disabled]:opacity-45 data-[disabled]:cursor-not-allowed`}
          >
            <span className="flex items-center gap-2">
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />{' '}
              {isGdrive ? '移入回收站' : '删除'}
            </span>
            <span className="text-[10px] opacity-70">Del</span>
          </ContextMenuItem>
        </>
      )}
    </>
  );
}
