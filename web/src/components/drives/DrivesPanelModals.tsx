import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import type { DriveTreeController } from './useDriveTree';

const addDriveModalLoader = createRetryableLazy(() =>
  import('./AddDriveModal').then((m) => ({ default: m.AddDriveModal }))
);
const importBenchDbModalLoader = createRetryableLazy(() =>
  import('./ImportBenchDbModal').then((m) => ({ default: m.ImportBenchDbModal }))
);
const editDriveModalLoader = createRetryableLazy(() =>
  import('./EditDriveModal').then((m) => ({ default: m.EditDriveModal }))
);
const driveDedupeModalLoader = createRetryableLazy(() =>
  import('./DriveDedupeModal').then((m) => ({ default: m.DriveDedupeModal }))
);

interface DrivesPanelModalsProps {
  ctrl: DriveTreeController;
}

export function DrivesPanelModals({ ctrl }: DrivesPanelModalsProps) {
  return (
    <>
      <LazyModalPresence open={ctrl.showAddModal}>
        {(open) => (
          <LazyModalSlot
            loader={addDriveModalLoader}
            open={open}
            label="手动添加网盘"
            contextDescription="当前网盘列表状态已保留"
            onClose={ctrl.closeAddDriveModal}
            render={(AddDriveModal) => <AddDriveModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={ctrl.showImportModal}>
        {(open) => (
          <LazyModalSlot
            loader={importBenchDbModalLoader}
            open={open}
            label="导入快照"
            contextDescription="当前网盘列表状态已保留"
            onClose={ctrl.closeImportBenchDbModal}
            render={(ImportBenchDbModal) => <ImportBenchDbModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editDrive}>
        {(_activeDrive, open) => (
          <LazyModalSlot
            loader={editDriveModalLoader}
            open={open}
            label="编辑网盘"
            contextDescription="当前网盘列表状态已保留"
            onClose={() => !ctrl.savingEdit && ctrl.setEditDrive(null)}
            render={(EditDriveModal) => <EditDriveModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={ctrl.showDedupeModal}>
        {(open) => (
          <LazyModalSlot
            loader={driveDedupeModalLoader}
            open={open}
            label="一键整合"
            contextDescription="当前重名检测结果已保留"
            onClose={() => ctrl.setShowDedupeModal(false)}
            render={(DriveDedupeModal) => <DriveDedupeModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
