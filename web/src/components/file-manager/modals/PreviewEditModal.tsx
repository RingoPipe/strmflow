import type { FmEntry } from '../../../types/filemanager';
import { Modal } from '../../ui/Modal';
import { PreviewEditBody } from './preview-edit/PreviewEditBody';
import { PreviewEditFooter } from './preview-edit/PreviewEditFooter';
import { usePreviewEditModal } from './preview-edit/usePreviewEditModal';

export function PreviewEditModal({
  open = true,
  medium,
  driveId,
  item,
  readOnly,
  onClose,
  onSaved,
}: {
  open?: boolean;
  medium: string;
  driveId: string;
  item: FmEntry;
  readOnly: boolean;
  onClose: () => void;
  onSaved: () => void;
}) {
  const {
    data,
    content,
    loading,
    saving,
    err,
    saveErr,
    canEdit,
    canSave,
    handleContentChange,
    handleSave,
  } = usePreviewEditModal({ medium, driveId, item, readOnly, onClose, onSaved });

  return (
    <Modal
      open={open}
      title={`文件预览 · ${item.name}`}
      widthCls="max-w-3xl"
      dirty={canSave}
      busy={saving}
      error={saveErr || undefined}
      onClose={onClose}
      footer={({ requestClose }) => (
        <PreviewEditFooter
          path={data?.path || item.path}
          canEdit={canEdit}
          canSave={canSave}
          saving={saving}
          onRequestClose={requestClose}
          onSave={() => void handleSave()}
        />
      )}
    >
      <PreviewEditBody
        medium={medium}
        driveId={driveId}
        item={item}
        data={data}
        content={content}
        loading={loading}
        err={err}
        readOnly={readOnly}
        onContentChange={handleContentChange}
      />
    </Modal>
  );
}
