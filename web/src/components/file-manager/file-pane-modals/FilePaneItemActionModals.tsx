import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { LazyModalSlot } from '../../ui/LazyModalSlot';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import {
  resolveBatchRenameModalData,
  resolvePreviewModalData,
  resolveTransferInitialMediumId,
  resolveTransferModalData,
  resolveTransferModalLabel,
} from './filePaneModalHelpers';
import {
  FILE_PANE_MODAL_CONTEXT_DESCRIPTION,
  batchRenameModalLoader,
  previewEditModalLoader,
  targetDirPickerModalLoader,
} from './filePaneModalLoaders';

export function FilePaneItemActionModals() {
  const { media, onAnyPaneShouldReload, activeMedium, peerLocation, readOnly } = useFilePaneMeta();
  const { selectedItems } = useFilePaneSelectionContext();
  const {
    previewTarget,
    setPreviewTarget,
    showBatchRename,
    setShowBatchRename,
    transferAction,
    setTransferAction,
    handleTransferSelectedTo,
  } = useFilePaneModalsContext();

  return (
    <>
      <LazyModalPresence data={resolvePreviewModalData(previewTarget, activeMedium)}>
        {(active, open) => (
          <LazyModalSlot
            loader={previewEditModalLoader}
            open={open}
            label="文件预览"
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
            onClose={() => setPreviewTarget(null)}
            render={(PreviewEditModal) => (
              <PreviewEditModal
                open={open}
                medium={active.medium.medium}
                driveId={active.medium.drive_id}
                item={active.item}
                readOnly={readOnly}
                onClose={() => setPreviewTarget(null)}
                onSaved={onAnyPaneShouldReload}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={resolveBatchRenameModalData(showBatchRename, activeMedium, selectedItems)}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={batchRenameModalLoader}
            open={open}
            label="批量重命名"
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
            onClose={() => setShowBatchRename(false)}
            render={(BatchRenameModal) => (
              <BatchRenameModal
                open={open}
                medium={active.medium.medium}
                driveId={active.medium.drive_id}
                items={active.items}
                onClose={() => setShowBatchRename(false)}
                onDone={onAnyPaneShouldReload}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={resolveTransferModalData(transferAction, activeMedium, selectedItems)}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={targetDirPickerModalLoader}
            open={open}
            label={resolveTransferModalLabel(active.action)}
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
            onClose={() => setTransferAction(null)}
            render={(TargetDirPickerModal) => (
              <TargetDirPickerModal
                open={open}
                action={active.action}
                itemCount={active.itemCount}
                srcMedium={active.medium.medium}
                srcDriveId={active.medium.drive_id}
                itemIds={active.itemIds}
                media={media}
                initialMediumId={resolveTransferInitialMediumId(peerLocation, active.medium)}
                onClose={() => setTransferAction(null)}
                onConfirm={(target) => handleTransferSelectedTo(active.action, target)}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
