import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from '../ui/LazyChunkBoundary';
import { Skeleton } from '../ui/Status';
import { TabPanel } from '../ui/UnderlineTabs';
import { DrivesListTab } from './DrivesListTab';
import type { DriveTreeController } from './useDriveTree';

const driveTreeTabLoader = createRetryableLazy(() =>
  import('./DriveTreeTab').then((m) => ({ default: m.DriveTreeTab }))
);
const driveDuplicatesTabLoader = createRetryableLazy(() =>
  import('./DriveDuplicatesTab').then((m) => ({ default: m.DriveDuplicatesTab }))
);

function TabLoadingFallback() {
  return (
    <div className="space-y-3 py-4" role="status" aria-busy="true" aria-label="加载中">
      <Skeleton className="h-9 w-64" />
      <Skeleton className="h-36 w-full" />
    </div>
  );
}

interface DrivesPanelTabContentProps {
  ctrl: DriveTreeController;
  tabsPrefix: string;
}

export function DrivesPanelTabContent({ ctrl, tabsPrefix }: DrivesPanelTabContentProps) {
  return (
    <TabPanel
      id={`${tabsPrefix}-panel-${ctrl.subTab}`}
      labelledBy={`${tabsPrefix}-tab-${ctrl.subTab}`}
    >
      {ctrl.subTab === 'list' && <DrivesListTab ctrl={ctrl} />}
      {ctrl.subTab === 'tree' && (
        <LazyChunkBoundary
          loader={driveTreeTabLoader}
          label="目录树浏览与选目录"
          fallback={<TabLoadingFallback />}
          resetKey={ctrl.subTab}
          render={(DriveTreeTab) => <DriveTreeTab ctrl={ctrl} />}
        />
      )}
      {ctrl.subTab === 'duplicates' && (
        <LazyChunkBoundary
          loader={driveDuplicatesTabLoader}
          label="重名检测与整合"
          fallback={<TabLoadingFallback />}
          resetKey={ctrl.subTab}
          render={(DriveDuplicatesTab) => <DriveDuplicatesTab ctrl={ctrl} />}
        />
      )}
    </TabPanel>
  );
}
