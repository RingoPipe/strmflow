import { Archive, ChevronDown, Download } from 'lucide-react';
import { FM_ARCHIVE_FORMATS } from '../../../api/filemanager';
import type { FmEntry } from '../../../types/filemanager';
import { PopoverMenu, PopoverMenuItem } from '../../ui/PopoverMenu';
import { btnGhostCls } from '../../ui/styles';
import type { FilePaneModalsSlice } from '../context/filePaneContext';

interface SelectionDownloadActionsProps {
  selectedItems: FmEntry[];
  canDirectDownload: boolean;
  busyAction: boolean;
  onDownloadDirect: FilePaneModalsSlice['handleDownloadDirect'];
  onDownloadArchive: FilePaneModalsSlice['handleDownloadArchive'];
}

export function SelectionDownloadActions({
  selectedItems,
  canDirectDownload,
  busyAction,
  onDownloadDirect,
  onDownloadArchive,
}: SelectionDownloadActionsProps) {
  return (
    <>
      {canDirectDownload && (
        <button
          type="button"
          disabled={busyAction}
          onClick={() => void onDownloadDirect(selectedItems)}
          className={btnGhostCls}
        >
          <Download className="h-3.5 w-3.5" aria-hidden="true" />
          {selectedItems.length === 1 ? '下载' : '直接下载'}
        </button>
      )}
      <PopoverMenu
        side="top"
        align="end"
        sideOffset={6}
        disabled={busyAction}
        className="z-[95] w-56 rounded-xl border border-border-default surface-elevated shadow-popover p-1.5 text-xs text-ink-primary"
        trigger={
          <button type="button" disabled={busyAction} className={btnGhostCls}>
            <Archive className="h-3.5 w-3.5" aria-hidden="true" />
            打包下载
            <ChevronDown className="h-3 w-3 opacity-70" aria-hidden="true" />
          </button>
        }
      >
        <div className="px-2.5 py-1 text-[10.5px] font-semibold text-ink-muted">
          选择压缩打包格式（{selectedItems.length} 项）
        </div>
        {FM_ARCHIVE_FORMATS.map((fmt) => (
          <PopoverMenuItem
            key={fmt.value}
            onSelect={() => void onDownloadArchive(selectedItems, fmt.value)}
            className="flex flex-col gap-0.5 rounded-lg px-2.5 py-1.5 hover:bg-surface-subtle focus:bg-surface-subtle"
          >
            <div className="flex items-center justify-between gap-2 font-medium">
              <span>{fmt.label}</span>
              <code className="text-[10px] text-ink-muted">{fmt.ext}</code>
            </div>
            <span className="text-[10.5px] text-ink-muted">{fmt.hint}</span>
          </PopoverMenuItem>
        ))}
      </PopoverMenu>
    </>
  );
}
