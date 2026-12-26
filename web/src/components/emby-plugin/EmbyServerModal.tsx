import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import type { EmbyServerModalProps } from './emby-server-modal/types';
import { EmbyBasicFieldsSection } from './emby-server-modal/EmbyBasicFieldsSection';
import { EmbyRefreshTriggersSection } from './emby-server-modal/EmbyRefreshTriggersSection';
import { EmbyPathMappingsSection } from './emby-server-modal/EmbyPathMappingsSection';
import { EmbyTestResultCard } from './emby-server-modal/EmbyTestResultCard';

export function EmbyServerModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  testing = false,
  fieldErrors = {},
  tasks,
  testInfo,
  onChangeItem,
  onTestConnection,
  onSave,
  onClose,
  onSelectLibraryLocation,
}: EmbyServerModalProps) {
  const isEditing = editing.idx >= 0;
  const { item } = editing;
  const serverLabel = item.server_type === 'jellyfin' ? 'Jellyfin' : 'Emby';

  return (
    <Modal
      open={open}
      title={isEditing ? `编辑 ${serverLabel} 服务器` : `添加 ${serverLabel} 服务器`}
      widthCls="max-w-2xl"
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
          <button
            type="button"
            disabled={saving || testing}
            aria-busy={testing || undefined}
            onClick={onTestConnection}
            className={btnSecondaryCls}
          >
            {testing ? '测试中...' : '测试连接并获取媒体库'}
          </button>
          <button
            type="button"
            disabled={saving}
            aria-busy={saving || undefined}
            onClick={onSave}
            className={btnPrimaryCls}
          >
            {saving ? '保存中...' : '保存'}
          </button>
        </>
      )}
    >
      <EmbyBasicFieldsSection
        item={item}
        isEditing={isEditing}
        fieldErrors={fieldErrors}
        onChangeItem={onChangeItem}
      />
      <EmbyRefreshTriggersSection item={item} onChangeItem={onChangeItem} />
      <EmbyPathMappingsSection item={item} tasks={tasks} onChangeItem={onChangeItem} />

      {testInfo && (
        <EmbyTestResultCard
          serverId={item.id}
          isEditing={isEditing}
          testInfo={testInfo}
          onSelectLibraryLocation={onSelectLibraryLocation}
        />
      )}
    </Modal>
  );
}
