import { Suspense, lazy } from 'react';
import { LazyModalPresence } from '../UiPrimitives';
import { MkdirModal } from './modals/MkdirModal';
import { SingleRenameModal } from './modals/SingleRenameModal';
import type { FilePaneController } from './hooks/useFilePaneState';

const BatchRenameModal = lazy(() =>
  import('./modals/BatchRenameModal').then((m) => ({ default: m.BatchRenameModal }))
);
const CompareStrmModal = lazy(() =>
  import('./modals/CompareStrmModal').then((m) => ({ default: m.CompareStrmModal }))
);
const PreviewEditModal = lazy(() =>
  import('./modals/PreviewEditModal').then((m) => ({ default: m.PreviewEditModal }))
);
const LocalOrganizeModal = lazy(() =>
  import('./modals/LocalOrganizeModal').then((m) => ({ default: m.LocalOrganizeModal }))
);
const SyncCloudModal = lazy(() =>
  import('./modals/SyncCloudModal').then((m) => ({ default: m.SyncCloudModal }))
);
const TargetDirPickerModal = lazy(() =>
  import('./modals/TargetDirPickerModal').then((m) => ({ default: m.TargetDirPickerModal }))
);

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
    handleMkdir,
    handleSingleRename,
    suggestedLocalOutputDir,
  } = ctrl;

  return (
    <>
      <LazyModalPresence open={showMkdir}>
        {(open) => (
          <MkdirModal
            open={open}
            name={mkdirName}
            busy={mkdirBusy}
            onNameChange={setMkdirName}
            onSubmit={handleMkdir}
            onClose={() => setShowMkdir(false)}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={renameTarget}>
        {(target, open) => (
          <SingleRenameModal
            open={open}
            originalName={target.name}
            draft={renameDraft}
            busy={renameBusy}
            onDraftChange={setRenameDraft}
            onSubmit={handleSingleRename}
            onClose={() => setRenameTarget(null)}
          />
        )}
      </LazyModalPresence>

      <Suspense fallback={null}>
        <LazyModalPresence
          data={
            previewTarget && activeMedium ? { item: previewTarget, medium: activeMedium } : null
          }
        >
          {(active, open) => (
            <PreviewEditModal
              open={open}
              medium={active.medium.medium}
              driveId={active.medium.drive_id}
              item={active.item}
              readOnly={readOnly}
              onClose={() => setPreviewTarget(null)}
              onSaved={onAnyPaneShouldReload}
              notify={notify}
            />
          )}
        </LazyModalPresence>

        <LazyModalPresence
          data={
            showBatchRename && activeMedium && selectedItems.length > 0
              ? { medium: activeMedium, items: selectedItems }
              : null
          }
        >
          {(active, open) => (
            <BatchRenameModal
              open={open}
              medium={active.medium.medium}
              driveId={active.medium.drive_id}
              items={active.items}
              onClose={() => setShowBatchRename(false)}
              onDone={onAnyPaneShouldReload}
              notify={notify}
            />
          )}
        </LazyModalPresence>

        <LazyModalPresence
          data={
            transferAction && activeMedium && selectedItems.length > 0
              ? { action: transferAction, medium: activeMedium, itemCount: selectedItems.length }
              : null
          }
        >
          {(active, open) => (
            <TargetDirPickerModal
              open={open}
              action={active.action}
              itemCount={active.itemCount}
              media={media}
              initialMediumId={peerLocation?.mediumId || active.medium.id}
              onClose={() => setTransferAction(null)}
              onConfirm={(target) => handleTransferSelectedTo(active.action, target)}
            />
          )}
        </LazyModalPresence>

        <LazyModalPresence
          data={
            showSyncModal && activeMedium && isGdrive && selectedItems.length > 0
              ? { medium: activeMedium, items: selectedItems }
              : null
          }
        >
          {(active, open) => (
            <SyncCloudModal
              open={open}
              driveId={active.medium.drive_id}
              selectedItems={active.items}
              tasks={tasks}
              defaultOutputDir={suggestedLocalOutputDir}
              onClose={() => setShowSyncModal(false)}
              onDone={onAnyPaneShouldReload}
              notify={notify}
            />
          )}
        </LazyModalPresence>

        <LazyModalPresence
          data={
            showCompareStrm && activeMedium && isGdrive && listing
              ? { medium: activeMedium, listing }
              : null
          }
        >
          {(active, open) => (
            <CompareStrmModal
              open={open}
              driveId={active.medium.drive_id}
              folderId={active.listing.current_id}
              cloudPath={active.listing.current_path}
              tasks={tasks}
              onClose={() => setShowCompareStrm(false)}
              notify={notify}
            />
          )}
        </LazyModalPresence>

        <LazyModalPresence
          data={showLocalOrganize && activeMedium && !isGdrive && listing ? { listing } : null}
        >
          {(active, open) => (
            <LocalOrganizeModal
              open={open}
              rootPath={active.listing.current_path}
              onClose={() => setShowLocalOrganize(false)}
              onDone={onAnyPaneShouldReload}
              notify={notify}
            />
          )}
        </LazyModalPresence>
      </Suspense>
    </>
  );
}
