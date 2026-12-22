import { useId } from 'react';
import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../types/tasks';
import { Modal } from '../ui/Modal';
import { Skeleton } from '../ui/Status';
import { TabPanel, UnderlineTabs } from '../ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from '../ui/LazyChunkBoundary';
import { TaskDirsTab } from './TaskDirsTab';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';
import type { TaskFieldErrors } from './useTaskEditor';

const taskScheduleTabLoader = createRetryableLazy(() =>
  import('./TaskScheduleTab').then((m) => ({ default: m.TaskScheduleTab }))
);
const taskStrmTabLoader = createRetryableLazy(() =>
  import('./TaskStrmTab').then((m) => ({ default: m.TaskStrmTab }))
);
const taskFilterTabLoader = createRetryableLazy(() =>
  import('./TaskFilterTab').then((m) => ({ default: m.TaskFilterTab }))
);
const taskMetaTabLoader = createRetryableLazy(() =>
  import('./TaskMetaTab').then((m) => ({ default: m.TaskMetaTab }))
);
const taskCleanTabLoader = createRetryableLazy(() =>
  import('./TaskCleanTab').then((m) => ({ default: m.TaskCleanTab }))
);

function ConfigTabLoadingFallback() {
  return (
    <div className="space-y-3 py-3" role="status" aria-busy="true" aria-label="加载中">
      <Skeleton className="h-8 w-48" />
      <Skeleton className="h-24 w-full" />
      <Skeleton className="h-24 w-full" />
    </div>
  );
}

export function TaskConfiguratorModal({
  open = true,
  editing,
  editTab,
  dirty = false,
  saving = false,
  fieldErrors = {},
  drives,
  pools,
  accounts,
  config,
  onTabChange,
  onChange,
  onSetMappings,
  onOpenDirPicker,
  onSave,
  onClose,
}: {
  open?: boolean;
  editing: SyncTask;
  editTab: TaskEditTab;
  dirty?: boolean;
  saving?: boolean;
  fieldErrors?: TaskFieldErrors;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  config: AppConfig;
  onTabChange: (tab: TaskEditTab) => void;
  onChange: (next: SyncTask) => void;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
  onSave: () => void;
  onClose: () => void;
}) {
  const tabsPrefix = useId();
  const hasDirsError = Boolean(
    fieldErrors.name ||
    fieldErrors.strm_output_dir ||
    fieldErrors.mount_check_group_id ||
    fieldErrors.folder_mappings
  );
  const hasStrmError = Boolean(fieldErrors.strm_mode || fieldErrors.cloud_base_url);

  return (
    <Modal
      open={open}
      title={editing.id ? `编辑任务 - ${editing.name}` : '新建同步任务'}
      widthCls="max-w-4xl"
      heightCls="sm:sf-modal-h-640"
      subheader={
        <UnderlineTabs
          ariaLabel="任务配置分组"
          idPrefix={tabsPrefix}
          tabs={[
            {
              key: 'dirs',
              label: '目录映射',
              count: getEffectiveMappings(editing).length,
              hasError: hasDirsError,
            },
            { key: 'schedule', label: '调度触发' },
            { key: 'strm', label: 'STRM 规则', hasError: hasStrmError },
            { key: 'filter', label: '过滤条件' },
            { key: 'meta', label: '元数据同步' },
            { key: 'clean', label: '清理与保护' },
          ]}
          active={editTab}
          onChange={onTabChange}
        />
      }
      dirty={dirty}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={saving}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button type="button" disabled={saving} onClick={onSave} className={btnPrimaryCls}>
            {saving ? '保存中...' : '保存任务'}
          </button>
        </>
      )}
    >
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
            render={(TaskFilterTab) => <TaskFilterTab editing={editing} onChange={onChange} />}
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
            render={(TaskCleanTab) => <TaskCleanTab editing={editing} onChange={onChange} />}
          />
        )}
      </TabPanel>
    </Modal>
  );
}
