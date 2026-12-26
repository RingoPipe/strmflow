import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { AppConfig } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';
import { LazyChunkBoundary } from '../../ui/LazyChunkBoundary';
import { TabPanel } from '../../ui/UnderlineTabs';
import { TaskDirsTab } from '../TaskDirsTab';
import type { TaskEditTab } from '../taskFormHelpers';
import type { TaskFieldErrors } from '../useTaskEditor';
import { ConfigTabLoadingFallback } from './ConfigTabLoadingFallback';
import {
  taskCleanTabLoader,
  taskFilterTabLoader,
  taskMetaTabLoader,
  taskScheduleTabLoader,
  taskStrmTabLoader,
} from './taskConfiguratorLoaders';

interface TaskConfiguratorTabContentProps {
  tabsPrefix: string;
  editTab: TaskEditTab;
  editing: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  config: AppConfig;
  fieldErrors: TaskFieldErrors;
  onChange: (next: SyncTask) => void;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
}

export function TaskConfiguratorTabContent({
  tabsPrefix,
  editTab,
  editing,
  drives,
  pools,
  accounts,
  config,
  fieldErrors,
  onChange,
  onSetMappings,
  onOpenDirPicker,
}: TaskConfiguratorTabContentProps) {
  return (
    <TabPanel id={`${tabsPrefix}-panel-${editTab}`} labelledBy={`${tabsPrefix}-tab-${editTab}`}>
      {editTab === 'dirs' && (
        <TaskDirsTab
          editing={editing}
          drives={drives}
          config={config}
          fieldErrors={fieldErrors}
          onChange={onChange}
          onSetMappings={onSetMappings}
          onOpenDirPicker={onOpenDirPicker}
        />
      )}
      {editTab === 'schedule' && (
        <LazyChunkBoundary
          loader={taskScheduleTabLoader}
          label="调度触发"
          fallback={<ConfigTabLoadingFallback />}
          resetKey={editTab}
          render={(TaskScheduleTab) => (
            <TaskScheduleTab
              editing={editing}
              drives={drives}
              pools={pools}
              accounts={accounts}
              fieldErrors={fieldErrors}
              onChange={onChange}
            />
          )}
        />
      )}
      {editTab === 'strm' && (
        <LazyChunkBoundary
          loader={taskStrmTabLoader}
          label="STRM 规则"
          fallback={<ConfigTabLoadingFallback />}
          resetKey={editTab}
          render={(TaskStrmTab) => (
            <TaskStrmTab editing={editing} fieldErrors={fieldErrors} onChange={onChange} />
          )}
        />
      )}
      {editTab === 'filter' && (
        <LazyChunkBoundary
          loader={taskFilterTabLoader}
          label="过滤条件"
          fallback={<ConfigTabLoadingFallback />}
          resetKey={editTab}
          render={(TaskFilterTab) => (
            <TaskFilterTab editing={editing} fieldErrors={fieldErrors} onChange={onChange} />
          )}
        />
      )}
      {editTab === 'meta' && (
        <LazyChunkBoundary
          loader={taskMetaTabLoader}
          label="元数据同步"
          fallback={<ConfigTabLoadingFallback />}
          resetKey={editTab}
          render={(TaskMetaTab) => (
            <TaskMetaTab
              editing={editing}
              drives={drives}
              pools={pools}
              accounts={accounts}
              onChange={onChange}
            />
          )}
        />
      )}
      {editTab === 'clean' && (
        <LazyChunkBoundary
          loader={taskCleanTabLoader}
          label="清理与保护"
          fallback={<ConfigTabLoadingFallback />}
          resetKey={editTab}
          render={(TaskCleanTab) => (
            <TaskCleanTab editing={editing} fieldErrors={fieldErrors} onChange={onChange} />
          )}
        />
      )}
    </TabPanel>
  );
}
