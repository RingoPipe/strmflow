import { Loader2 } from 'lucide-react';
import {
  BatchRenameModal,
  CompareStrmModal,
  PreviewEditModal,
  LocalOrganizeModal,
  SyncCloudModal,
  TargetDirPickerModal,
} from '../FileManagerModals';
import {
  Modal,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';
import type { FilePaneController } from './useFilePane';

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
      {/* Inline Mkdir Modal */}
      {showMkdir && (
        <Modal
          title="新建文件夹"
          widthCls="max-w-sm"
          onClose={() => !mkdirBusy && setShowMkdir(false)}
          footer={
            <>
              <button type="button" onClick={() => setShowMkdir(false)} disabled={mkdirBusy} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={mkdirBusy || !mkdirName.trim()}
                onClick={(e) => void handleMkdir(e)}
                className={btnPrimaryCls}
              >
                {mkdirBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                创建
              </button>
            </>
          }
        >
          <form onSubmit={(e) => void handleMkdir(e)}>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1.5">文件夹名称</label>
            <input
              value={mkdirName}
              onChange={(e) => setMkdirName(e.target.value)}
              autoFocus
              placeholder="输入名称"
              className={inputCls}
            />
          </form>
        </Modal>
      )}

      {/* Inline Single Rename Modal */}
      {renameTarget && (
        <Modal
          title="重命名"
          widthCls="max-w-md"
          onClose={() => !renameBusy && setRenameTarget(null)}
          footer={
            <>
              <button type="button" onClick={() => setRenameTarget(null)} disabled={renameBusy} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={renameBusy || !renameDraft.trim() || renameDraft.trim() === renameTarget.name}
                onClick={(e) => void handleSingleRename(e)}
                className={btnPrimaryCls}
              >
                {renameBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                确定
              </button>
            </>
          }
        >
          <form onSubmit={(e) => void handleSingleRename(e)} className="space-y-2">
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400">新名称</label>
            <input
              value={renameDraft}
              onChange={(e) => setRenameDraft(e.target.value)}
              autoFocus
              className={`${inputCls} font-mono`}
            />
          </form>
        </Modal>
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
