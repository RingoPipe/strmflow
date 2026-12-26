import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { CheckSquare, FolderPlus, GitCompare, Radio, RefreshCw, Wrench } from 'lucide-react';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { ContextMenuItem } from './ContextMenuItem';
import {
  CONTEXT_MENU_ITEM_BETWEEN_CLS,
  CONTEXT_MENU_ITEM_CLS,
  CONTEXT_MENU_SEPARATOR_CLS,
} from './contextMenuHelpers';

export function BlankContextMenuItems() {
  const { readOnly, isGdrive } = useFilePaneMeta();
  const { refreshCurrent } = useFilePaneNavigation();
  const { displayedEntries } = useFilePaneSearch();
  const { selectedIds, closeContextMenu: onClose, toggleSelectAll } = useFilePaneSelectionContext();
  const { setMkdirName, setMkdirError, setShowMkdir, setShowCompareStrm, setShowLocalOrganize } =
    useFilePaneModalsContext();

  const selectedCount = selectedIds.size;
  const displayedCount = displayedEntries.length;

  return (
    <>
      <ContextMenuItem
        onSelect={() => {
          onClose(true);
          void refreshCurrent(false);
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷新列表
      </ContextMenuItem>
      {isGdrive && (
        <ContextMenuItem
          onSelect={() => {
            onClose(true);
            void refreshCurrent(true);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <Radio className="h-3.5 w-3.5 text-ink-success" aria-hidden="true" /> 实时刷新 (API)
        </ContextMenuItem>
      )}
      {!readOnly && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            setMkdirName('');
            setMkdirError?.('');
            setShowMkdir(true);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" /> 新建文件夹
        </ContextMenuItem>
      )}
      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
      <ContextMenuItem
        onSelect={() => {
          onClose(true);
          toggleSelectAll();
        }}
        className={CONTEXT_MENU_ITEM_BETWEEN_CLS}
      >
        <span className="flex items-center gap-2">
          <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
          {selectedCount === displayedCount && displayedCount > 0 ? '取消全选' : '全选当前列表'}
        </span>
        <span className="text-[10px] text-ink-muted">Ctrl+A</span>
      </ContextMenuItem>
      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
      {isGdrive ? (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            setShowCompareStrm(true);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <GitCompare className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" /> 对照本地 STRM
        </ContextMenuItem>
      ) : (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            setShowLocalOrganize(true);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <Wrench className="h-3.5 w-3.5 text-amber-600" aria-hidden="true" /> 本地目录整理
        </ContextMenuItem>
      )}
    </>
  );
}
