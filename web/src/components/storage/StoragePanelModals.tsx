import type { AppConfig } from '../../types/config';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { AlistTargetModal } from './AlistTargetModal';
import { MountCheckModal } from './MountCheckModal';
import { RcloneTargetModal } from './RcloneTargetModal';
import type { StoragePanelController } from './storagePanelTabs';

interface StoragePanelModalsProps {
  sharedRegexMappings: AppConfig['rclone_shared_mappings'];
  ctrl: StoragePanelController;
}

export function StoragePanelModals({ sharedRegexMappings, ctrl }: StoragePanelModalsProps) {
  return (
    <>
      <LazyModalPresence data={ctrl.editRc}>
        {(editRc, open) => (
          <RcloneTargetModal
            open={open}
            editing={editRc}
            dirty={ctrl.editRcDirty}
            saving={ctrl.savingRc}
            testing={ctrl.testingRclone}
            fieldErrors={ctrl.rcFieldErrors}
            sharedRegexMappings={sharedRegexMappings}
            onChange={ctrl.setEditRc}
            onClose={() => ctrl.setEditRc(null)}
            onTest={ctrl.testRclone}
            onSave={ctrl.saveRcloneItem}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editAl}>
        {(editAl, open) => (
          <AlistTargetModal
            open={open}
            editing={editAl}
            dirty={ctrl.editAlDirty}
            saving={ctrl.savingAl}
            testing={ctrl.testingAlist}
            fieldErrors={ctrl.alFieldErrors}
            onChange={ctrl.setEditAl}
            onClose={() => ctrl.setEditAl(null)}
            onTest={ctrl.testAlist}
            onSave={ctrl.saveAlistItem}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editMount}>
        {(editMount, open) => (
          <MountCheckModal
            open={open}
            editing={editMount}
            dirty={ctrl.editMountDirty}
            saving={ctrl.savingMount}
            fieldErrors={ctrl.mountFieldErrors}
            onChange={ctrl.setEditMount}
            onClose={() => ctrl.setEditMount(null)}
            onSave={ctrl.saveMountItem}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
