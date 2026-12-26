import { FolderPlus, GitCompare, RefreshCw, Wrench } from 'lucide-react';
import { btnGhostCls } from '../../ui/styles';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
} from '../context/filePaneContext';

export function ToolbarActions() {
  const { readOnly, isGdrive } = useFilePaneMeta();
  const { listing, handleNotifyRefresh } = useFilePaneNavigation();
  const {
    busyAction,
    setMkdirName,
    setMkdirError,
    setShowMkdir,
    setShowCompareStrm,
    setShowLocalOrganize,
  } = useFilePaneModalsContext();
  const hasListing = Boolean(listing);

  return (
    <div className="flex flex-wrap items-center justify-end gap-2 shrink-0 max-w-full">
      {!readOnly && (
        <button
          type="button"
          disabled={!hasListing}
          onClick={() => {
            setMkdirName('');
            setMkdirError?.('');
            setShowMkdir(true);
          }}
          className={`${btnGhostCls} whitespace-nowrap px-2.5`}
        >
          <FolderPlus className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          新建文件夹
        </button>
      )}
      {isGdrive ? (
        <>
          <button
            type="button"
            disabled={!hasListing}
            onClick={() => setShowCompareStrm(true)}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <GitCompare
              className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
              aria-hidden="true"
            />
            对照 STRM
          </button>
          <button
            type="button"
            disabled={busyAction || !hasListing}
            onClick={() => void handleNotifyRefresh(true, false)}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <RefreshCw className="h-3 w-3 shrink-0" aria-hidden="true" />刷 Rclone
          </button>
        </>
      ) : (
        <>
          <button
            type="button"
            disabled={!hasListing}
            onClick={() => setShowLocalOrganize(true)}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <Wrench
              className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
            目录整理
          </button>
          <button
            type="button"
            disabled={busyAction || !hasListing}
            onClick={() => void handleNotifyRefresh(false, true)}
            className={`${btnGhostCls} whitespace-nowrap px-2.5`}
          >
            <RefreshCw className="h-3 w-3 shrink-0" aria-hidden="true" />刷 Emby
          </button>
        </>
      )}
    </div>
  );
}
