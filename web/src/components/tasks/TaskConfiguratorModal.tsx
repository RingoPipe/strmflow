import { useId } from 'react';
import type {
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  TaskFolderMapping,
} from '../../types';
import { Modal, TabPanel, UnderlineTabs, btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';
import { TaskCleanTab } from './TaskCleanTab';
import { TaskDirsTab } from './TaskDirsTab';
import { TaskFilterTab } from './TaskFilterTab';
import { TaskMetaTab } from './TaskMetaTab';
import { TaskScheduleTab } from './TaskScheduleTab';
import { TaskStrmTab } from './TaskStrmTab';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';

export function TaskConfiguratorModal({
  open = true,
  editing,
  editTab,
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

  return (
    <Modal
      open={open}
      title={editing.id ? `编辑任务 - ${editing.name}` : '新建同步任务'}
      widthCls="max-w-4xl"
      onClose={onClose}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondaryCls}>
            取消
          </button>
          <button type="button" onClick={onSave} className={btnPrimaryCls}>
            保存任务
          </button>
        </>
      }
    >
      <div className="mb-4">
        <UnderlineTabs
          ariaLabel="任务配置分组"
          idPrefix={tabsPrefix}
          tabs={[
            { key: 'dirs', label: '目录映射', count: getEffectiveMappings(editing).length },
            { key: 'schedule', label: '调度触发' },
            { key: 'strm', label: 'STRM 规则' },
            { key: 'filter', label: '过滤条件' },
            { key: 'meta', label: '元数据同步' },
            { key: 'clean', label: '清理与保护' },
          ]}
          active={editTab}
          onChange={onTabChange}
        />
      </div>

      <TabPanel
        key={editTab}
        id={`${tabsPrefix}-panel-${editTab}`}
        labelledBy={`${tabsPrefix}-tab-${editTab}`}
        className="animate-tab-enter focus:outline-none"
      >
        {editTab === 'dirs' && (
          <TaskDirsTab
            editing={editing}
            drives={drives}
            config={config}
            onChange={onChange}
            onSetMappings={onSetMappings}
            onOpenDirPicker={onOpenDirPicker}
          />
        )}
        {editTab === 'schedule' && (
          <TaskScheduleTab
            editing={editing}
            drives={drives}
            pools={pools}
            accounts={accounts}
            onChange={onChange}
          />
        )}
        {editTab === 'strm' && <TaskStrmTab editing={editing} onChange={onChange} />}
        {editTab === 'filter' && <TaskFilterTab editing={editing} onChange={onChange} />}
        {editTab === 'meta' && (
          <TaskMetaTab
            editing={editing}
            drives={drives}
            pools={pools}
            accounts={accounts}
            onChange={onChange}
          />
        )}
        {editTab === 'clean' && <TaskCleanTab editing={editing} onChange={onChange} />}
      </TabPanel>
    </Modal>
  );
}
