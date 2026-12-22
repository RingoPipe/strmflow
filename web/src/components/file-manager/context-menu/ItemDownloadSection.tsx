import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { Archive, ChevronRight, Download } from 'lucide-react';
import { FM_ARCHIVE_FORMATS, type FmArchiveFormat } from '../../../api/filemanager';
import type { FmEntry } from '../../../types/filemanager';
import { PopoverMenuItem } from '../../ui/PopoverMenu';
import {
  CONTEXT_MENU_ITEM_BETWEEN_CLS,
  CONTEXT_MENU_ITEM_CLS,
  CONTEXT_MENU_SUBCONTENT_CLS,
} from './contextMenuHelpers';

export function ItemDownloadSection({
  targets,
  canDirect,
  busyAction,
  onClose,
  onDownloadDirect,
  onDownloadArchive,
}: {
  targets: FmEntry[];
  canDirect: boolean;
  busyAction: boolean;
  onClose: (restoreFocus: boolean) => void;
  onDownloadDirect: (items: FmEntry[]) => Promise<void>;
  onDownloadArchive: (items: FmEntry[], format: FmArchiveFormat) => Promise<void>;
}) {
  return (
    <>
      {canDirect && (
        <DropdownMenu.Item
          disabled={busyAction}
          onSelect={() => {
            onClose(false);
            void onDownloadDirect(targets);
          }}
          className={`${CONTEXT_MENU_ITEM_CLS} data-[disabled]:opacity-45 data-[disabled]:cursor-not-allowed`}
        >
          <Download
            className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
          {targets.length === 1 ? '下载文件' : `直接下载 (${targets.length} 个)`}
        </DropdownMenu.Item>
      )}
      <DropdownMenu.Sub>
        <DropdownMenu.SubTrigger
          disabled={busyAction}
          className={`${CONTEXT_MENU_ITEM_BETWEEN_CLS} data-[disabled]:opacity-45 data-[disabled]:cursor-not-allowed`}
        >
          <span className="inline-flex items-center gap-2">
            <Archive className="h-3.5 w-3.5 text-ink-secondary" aria-hidden="true" />
            打包下载
          </span>
          <ChevronRight className="h-3.5 w-3.5 opacity-60" aria-hidden="true" />
        </DropdownMenu.SubTrigger>
        <DropdownMenu.Portal>
          <DropdownMenu.SubContent sideOffset={4} className={CONTEXT_MENU_SUBCONTENT_CLS}>
            {FM_ARCHIVE_FORMATS.map((fmt) => (
              <PopoverMenuItem
                key={fmt.value}
                disabled={busyAction}
                onSelect={() => {
                  onClose(false);
                  void onDownloadArchive(targets, fmt.value);
                }}
                className="flex flex-col items-start gap-0.5 px-3 py-1.5 hover:bg-surface-subtle hover:text-ink-primary focus:bg-surface-subtle data-[highlighted]:bg-surface-subtle"
              >
                <div className="w-full flex items-center justify-between gap-2">
                  <span className="font-medium">{fmt.label}</span>
                  <code className="text-[10px] text-ink-muted">{fmt.ext}</code>
                </div>
                <span className="text-[10.5px] text-ink-muted">{fmt.hint}</span>
              </PopoverMenuItem>
            ))}
          </DropdownMenu.SubContent>
        </DropdownMenu.Portal>
      </DropdownMenu.Sub>
    </>
  );
}
