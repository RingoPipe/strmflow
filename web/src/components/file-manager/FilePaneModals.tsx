import { LazyModalPresence } from '../ui/LazyModalPresence';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import { MkdirModal } from './modals/MkdirModal';
import { SingleRenameModal } from './modals/SingleRenameModal';
import type { FilePaneController } from './hooks/useFilePaneState';

const batchRenameModalLoader = createRetryableLazy(() =>
  import('./modals/BatchRenameModal').then((m) => ({ default: m.BatchRenameModal }))
);
const compareStrmModalLoader = createRetryableLazy(() =>
  import('./modals/CompareStrmModal').then((m) => ({ default: m.CompareStrmModal }))
);
const previewEditModalLoader = createRetryableLazy(() =>
  import('./modals/PreviewEditModal').then((m) => ({ default: m.PreviewEditModal }))
);
const localOrganizeModalLoader = createRetryableLazy(() =>
  import('./modals/LocalOrganizeModal').then((m) => ({ default: m.LocalOrganizeModal }))
);
const syncCloudModalLoader = createRetryableLazy(() =>
  import('./modals/SyncCloudModal').then((m) => ({ default: m.SyncCloudModal }))
);
const targetDirPickerModalLoader = createRetryableLazy(() =>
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
    mkdirError,
    setMkdirError,
    renameTarget,
    setRenameTarget,
    renameDraft,
    setRenameDraft,
    renameBusy,
    renameError,
    setRenameError,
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
            error={mkdirError || undefined}
            onNameChange={(val) => {
              setMkdirName(val);
              if (mkdirError) setMkdirError('');
            }}
            onSubmit={handleMkdir}
            onClose={() => {
              setShowMkdir(false);
              setMkdirError('');
            }}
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
            error={renameError || undefined}
            onDraftChange={(val) => {
              setRenameDraft(val);
              if (renameError) setRenameError('');
            }}
            onSubmit={handleSingleRename}
            onClose={() => {
              setRenameTarget(null);
              setRenameError('');
            }}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={previewTarget && activeMedium ? { item: previewTarget, medium: activeMedium } : null}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={previewEditModalLoader}
            open={open}
            label="文件预览"
            contextDescription="当前文件列表与选中状态已保留"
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
                notify={notify}
              />
            )}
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
          <LazyModalSlot
            loader={batchRenameModalLoader}
            open={open}
            label="智能批量重命名"
            contextDescription="当前文件列表与选中状态已保留"
            onClose={() => setShowBatchRename(false)}
            render={(BatchRenameModal) => (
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
          <LazyModalSlot
            loader={targetDirPickerModalLoader}
            open={open}
            label={active.action === 'move' ? '移动项目到目标位置' : '复制项目到目标位置'}
            contextDescription="当前文件列表与选中状态已保留"
            onClose={() => setTransferAction(null)}
            render={(TargetDirPickerModal) => (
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
          <LazyModalSlot
            loader={syncCloudModalLoader}
            open={open}
            label="同步到本地"
            contextDescription="当前文件列表与选中状态已保留"
            onClose={() => setShowSyncModal(false)}
            render={(SyncCloudModal) => (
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
          <LazyModalSlot
            loader={compareStrmModalLoader}
            open={open}
            label="网盘与本地 STRM 对照"
            contextDescription="当前文件列表与选中状态已保留"
            onClose={() => setShowCompareStrm(false)}
            render={(CompareStrmModal) => (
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
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={showLocalOrganize && activeMedium && !isGdrive && listing ? { listing } : null}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={localOrganizeModalLoader}
            open={open}
            label="本地目录整理"
            contextDescription="当前文件列表与选中状态已保留"
            onClose={() => setShowLocalOrganize(false)}
            render={(LocalOrganizeModal) => (
              <LocalOrganizeModal
                open={open}
                rootPath={active.listing.current_path}
                onClose={() => setShowLocalOrganize(false)}
                onDone={onAnyPaneShouldReload}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
