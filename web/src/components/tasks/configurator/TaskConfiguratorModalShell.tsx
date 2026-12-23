import { useId } from 'react';
import { Modal } from '../../ui/Modal';
import { UnderlineTabs } from '../../ui/UnderlineTabs';
import { TaskConfiguratorFooter } from './TaskConfiguratorFooter';
import { TaskConfiguratorTabContent } from './TaskConfiguratorTabContent';
import { buildTaskConfiguratorTabs, getTaskConfiguratorTitle } from './taskConfiguratorHelpers';
import type { TaskConfiguratorModalProps } from './types';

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
}: TaskConfiguratorModalProps) {
  const tabsPrefix = useId();
  const tabs = buildTaskConfiguratorTabs(editing, fieldErrors);

  return (
    <Modal
      open={open}
      title={getTaskConfiguratorTitle(editing)}
      widthCls="max-w-4xl"
      heightCls="sm:sf-modal-h-640"
      subheader={
        <UnderlineTabs
          ariaLabel="任务配置分组"
          idPrefix={tabsPrefix}
          tabs={tabs}
          active={editTab}
          onChange={onTabChange}
        />
      }
      dirty={dirty}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <TaskConfiguratorFooter saving={saving} onRequestClose={requestClose} onSave={onSave} />
      )}
    >
      <TaskConfiguratorTabContent
        tabsPrefix={tabsPrefix}
        editTab={editTab}
        editing={editing}
        drives={drives}
        pools={pools}
        accounts={accounts}
        config={config}
        fieldErrors={fieldErrors}
        onChange={onChange}
        onSetMappings={onSetMappings}
        onOpenDirPicker={onOpenDirPicker}
      />
    </Modal>
  );
}
