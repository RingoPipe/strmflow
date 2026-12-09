import {
  BatchRenameModal,
  CompareStrmModal,
  PreviewEditModal,
  LocalOrganizeModal,
  SyncCloudModal,
  TargetDirPickerModal,
} from '../FileManagerModals';
import { MkdirModal } from './modals/MkdirModal';
import { SingleRenameModal } from './modals/SingleRenameModal';
import type { FilePaneController } from './hooks/useFilePaneState';

export function FilePaneModals({ ctrl }: { ctrl: FilePaneController }) {
  const {
    media,
    tasks,
    onAnyPaneShouldReload,
    notify,
    activeMedium,
    listing,
    showMkdir,
    setShowMkdir,
    mkdirName,
    setMkdirName,
    mkdirBusy,
    renameTarget,
    setRenameTarget,
    renameDraft,
    setRenameDraft,
    renameBusy,
    previewTarget,
    setPreviewTarget,
    showBatchRename,
    setShowBatchRename,
    transferAction,
    setTransferAction,
    showSyncModal,
    setShowSyncModal,
    showCompareStrm,
    setShowCompareStrm,
    showLocalOrganize,
    setShowLocalOrganize,
    peerLocation,
    selectedItems,
    readOnly,
    isGdrive,
    handleTransferSelectedTo,
    refreshCurrent,
    handleMkdir,
    handleSingleRename,
    suggestedLocalOutputDir,
  } = ctrl;

  return (
    <>
      {showMkdir && (
        <MkdirModal
          name={mkdirName}
          busy={mkdirBusy}
          onNameChange={setMkdirName}
          onSubmit={handleMkdir}
          onClose={() => setShowMkdir(false)}
        />
      )}

      {renameTarget && (
        <SingleRenameModal
          originalName={renameTarget.name}
          draft={renameDraft}
          busy={renameBusy}
          onDraftChange={setRenameDraft}
          onSubmit={handleSingleRename}
          onClose={() => setRenameTarget(null)}
        />
      )}

      {/* Feature Modals */}
      {previewTarget && activeMedium && (
        <PreviewEditModal
          medium={activeMedium.medium}
          driveId={activeMedium.drive_id}
          item={previewTarget}
          readOnly={readOnly}
          onClose={() => setPreviewTarget(null)}
          onSaved={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}

      {showBatchRename && activeMedium && selectedItems.length > 0 && (
        <BatchRenameModal
          medium={activeMedium.medium}
          driveId={activeMedium.drive_id}
          items={selectedItems}
          onClose={() => setShowBatchRename(false)}
          onDone={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}

      {transferAction && activeMedium && selectedItems.length > 0 && (
        <TargetDirPickerModal
          action={transferAction}
          itemCount={selectedItems.length}
          media={media}
          initialMediumId={peerLocation?.mediumId || activeMedium.id}
          onClose={() => setTransferAction(null)}
          onConfirm={(target) => handleTransferSelectedTo(transferAction, target)}
        />
      )}

      {showSyncModal && activeMedium && isGdrive && selectedItems.length > 0 && (
        <SyncCloudModal
          driveId={activeMedium.drive_id}
          selectedItems={selectedItems}
          tasks={tasks}
          defaultOutputDir={suggestedLocalOutputDir}
          onClose={() => setShowSyncModal(false)}
          onDone={onAnyPaneShouldReload}
          notify={notify}
        />
      )}

      {showCompareStrm && activeMedium && isGdrive && listing && (
        <CompareStrmModal
          driveId={activeMedium.drive_id}
          folderId={listing.current_id}
          cloudPath={listing.current_path}
          tasks={tasks}
          onClose={() => setShowCompareStrm(false)}
          notify={notify}
        />
      )}

      {showLocalOrganize && activeMedium && !isGdrive && listing && (
        <LocalOrganizeModal
          rootPath={listing.current_path}
          onClose={() => setShowLocalOrganize(false)}
          onDone={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}
    </>
  );
}
