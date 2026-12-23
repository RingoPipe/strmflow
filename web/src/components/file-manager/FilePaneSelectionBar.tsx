import { FloatingActionDock } from '../ui/PrecisionPrimitives';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from './context/filePaneContext';
import { SelectionDownloadActions } from './selection-bar/SelectionDownloadActions';
import { SelectionStatusFooter } from './selection-bar/SelectionStatusFooter';
import { SelectionTransferActions } from './selection-bar/SelectionTransferActions';
import {
  canDirectDownloadEntries,
  getSelectionDockLabel,
} from './selection-bar/selectionBarHelpers';

export function FilePaneSelectionBar() {
  const { paneLabel, isActivePane, compact, peerLocation, readOnly, isGdrive, canTransferToPeer } =
    useFilePaneMeta();
  const { listing } = useFilePaneNavigation();
  const { entryCounts } = useFilePaneSearch();
  const { anchorIdxRef, setSelectedIds, selectedItems } = useFilePaneSelectionContext();
  const {
    setShowBatchRename,
    setTransferAction,
    setShowSyncModal,
    busyAction,
    handleDelete,
    handleDownloadDirect,
    handleDownloadArchive,
    handleTransferSelectedTo,
  } = useFilePaneModalsContext();

  const canDirectDownload = canDirectDownloadEntries(selectedItems);
  const dockLabel = getSelectionDockLabel(paneLabel);

  return (
    <>
      <FloatingActionDock visible={isActivePane && selectedItems.length > 0} label={dockLabel}>
        <div className="flex items-center gap-2 text-xs font-medium text-ink-primary tabular-nums">
          <span>已选 {selectedItems.length} 项</span>
          <button
            type="button"
            onClick={() => {
              setSelectedIds(new Set());
              anchorIdxRef.current = null;
            }}
            className="text-[11px] text-ink-muted hover:text-ink-primary underline hover:no-underline"
          >
            取消全选
          </button>
        </div>
        <span aria-hidden="true" className="h-3.5 w-px bg-border-default" />
        <div className="flex flex-wrap items-center gap-1.5">
          <SelectionDownloadActions
            selectedItems={selectedItems}
            canDirectDownload={canDirectDownload}
            busyAction={busyAction}
            onDownloadDirect={handleDownloadDirect}
            onDownloadArchive={handleDownloadArchive}
          />
          <SelectionTransferActions
            selectedItems={selectedItems}
            isGdrive={isGdrive}
            readOnly={readOnly}
            busyAction={busyAction}
            canTransferToPeer={canTransferToPeer}
            peerLocation={peerLocation}
            onOpenSyncModal={() => setShowSyncModal(true)}
            onOpenBatchRename={() => setShowBatchRename(true)}
            onSelectTransferAction={setTransferAction}
            onTransferSelectedTo={handleTransferSelectedTo}
            onDelete={handleDelete}
          />
        </div>
      </FloatingActionDock>

      <SelectionStatusFooter
        entryCounts={entryCounts}
        compact={compact}
        currentPath={listing?.current_path}
      />
    </>
  );
}
