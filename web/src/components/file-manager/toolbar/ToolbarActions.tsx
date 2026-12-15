import { FolderPlus, GitCompare, RefreshCw, Wrench } from 'lucide-react';
import { btnGhostCls } from '../../UiPrimitives';

interface ToolbarActionsProps {
  readOnly: boolean;
  isGdrive: boolean;
  hasListing: boolean;
  busyAction: boolean;
  onOpenMkdir: () => void;
  onOpenCompareStrm: () => void;
  onRefreshRclone: () => void;
  onOpenLocalOrganize: () => void;
  onRefreshEmby: () => void;
}

export function ToolbarActions({
  readOnly,
  isGdrive,
  hasListing,
  busyAction,
  onOpenMkdir,
  onOpenCompareStrm,
  onRefreshRclone,
  onOpenLocalOrganize,
  onRefreshEmby,
}: ToolbarActionsProps) {
  return (
    <div className="flex flex-wrap items-center justify-end gap-2 shrink-0 max-w-full">
      {!readOnly && (
        <button
          type="button"
          onClick={onOpenMkdir}
          className={`${btnGhostCls} whitespace-nowrap px-2.5`}
        >
          <FolderPlus className="h-3.5 w-3.5 shrink-0" />
          新建文件夹
        </button>
      )}
      {isGdrive ? (
        <>
          <button
            type="button"
            disabled={!hasListing}
            onClick={onOpenCompareStrm}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <GitCompare className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
            对照 STRM
          </button>
          <button
            type="button"
            disabled={busyAction || !hasListing}
            onClick={onRefreshRclone}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <RefreshCw className="h-3 w-3 shrink-0" />刷 Rclone
          </button>
        </>
      ) : (
        <>
          <button
            type="button"
            disabled={!hasListing}
            onClick={onOpenLocalOrganize}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <Wrench className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
            目录整理
          </button>
          <button
            type="button"
            disabled={busyAction || !hasListing}
            onClick={onRefreshEmby}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <RefreshCw className="h-3 w-3 shrink-0" />刷 Emby
          </button>
        </>
      )}
    </div>
  );
}
