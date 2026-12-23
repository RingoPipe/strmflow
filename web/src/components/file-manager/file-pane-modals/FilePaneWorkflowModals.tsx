import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { LazyModalSlot } from '../../ui/LazyModalSlot';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import {
  resolveCompareStrmModalData,
  resolveLocalOrganizeModalData,
  resolveSyncCloudModalData,
} from './filePaneModalHelpers';
import {
  FILE_PANE_MODAL_CONTEXT_DESCRIPTION,
  compareStrmModalLoader,
  localOrganizeModalLoader,
  syncCloudModalLoader,
} from './filePaneModalLoaders';

export function FilePaneWorkflowModals() {
  const { tasks, onAnyPaneShouldReload, activeMedium, isGdrive, suggestedLocalOutputDir } =
    useFilePaneMeta();
  const { listing } = useFilePaneNavigation();
  const { selectedItems } = useFilePaneSelectionContext();
  const {
    showSyncModal,
    setShowSyncModal,
    showCompareStrm,
    setShowCompareStrm,
    showLocalOrganize,
    setShowLocalOrganize,
  } = useFilePaneModalsContext();

  return (
    <>
      <LazyModalPresence
        data={resolveSyncCloudModalData(showSyncModal, activeMedium, isGdrive, selectedItems)}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={syncCloudModalLoader}
            open={open}
            label="同步到本地"
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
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
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={resolveCompareStrmModalData(showCompareStrm, activeMedium, isGdrive, listing)}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={compareStrmModalLoader}
            open={open}
            label="网盘与本地 STRM 对照"
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
            onClose={() => setShowCompareStrm(false)}
            render={(CompareStrmModal) => (
              <CompareStrmModal
                open={open}
                driveId={active.medium.drive_id}
                folderId={active.listing.current_id}
                cloudPath={active.listing.current_path}
                tasks={tasks}
                onClose={() => setShowCompareStrm(false)}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={resolveLocalOrganizeModalData(showLocalOrganize, activeMedium, isGdrive, listing)}
      >
        {(active, open) => (
          <LazyModalSlot
            loader={localOrganizeModalLoader}
            open={open}
            label="本地目录整理"
            contextDescription={FILE_PANE_MODAL_CONTEXT_DESCRIPTION}
            onClose={() => setShowLocalOrganize(false)}
            render={(LocalOrganizeModal) => (
              <LocalOrganizeModal
                open={open}
                rootPath={active.listing.current_path}
                onClose={() => setShowLocalOrganize(false)}
                onDone={onAnyPaneShouldReload}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
