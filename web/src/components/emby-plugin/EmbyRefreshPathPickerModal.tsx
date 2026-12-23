import { TargetDirBrowserView } from '../file-manager/modals/target-dir-picker/TargetDirBrowserView';
import { Modal } from '../ui/Modal';
import { EmbyMetaInspectBanner } from './EmbyMetaInspectBanner';
import { EmbyRefreshPathPickerFooter } from './EmbyRefreshPathPickerFooter';
import { EmbyRefreshPathPickerMediumSelect } from './EmbyRefreshPathPickerMediumSelect';
import { useEmbyRefreshPathPicker } from './useEmbyRefreshPathPicker';

export interface EmbyRefreshPathPickerModalProps {
  open?: boolean;
  onClose: () => void;
  onSelectPath: (path: string) => void;
}

export function EmbyRefreshPathPickerModal({
  open = true,
  onClose,
  onSelectPath,
}: EmbyRefreshPathPickerModalProps) {
  const {
    media,
    selectedMediumId,
    listing,
    dirs,
    totalDirCount,
    searchQuery,
    setSearchQuery,
    listLoading,
    err,
    currentPath,
    inspectResult,
    inspectLoading,
    inspectErr,
    handleMediumChange,
    handleNavigate,
  } = useEmbyRefreshPathPicker(open);

  const handleConfirm = () => {
    if (!currentPath) return;
    onSelectPath(currentPath);
    onClose();
  };

  return (
    <Modal
      open={open}
      title="选择刷新目录（本地 STRM 或网盘）"
      widthCls="max-w-2xl"
      onClose={onClose}
      footer={
        <EmbyRefreshPathPickerFooter
          currentPath={currentPath}
          listLoading={listLoading}
          onClose={onClose}
          onConfirm={handleConfirm}
        />
      }
    >
      <div className="space-y-3">
        <EmbyRefreshPathPickerMediumSelect
          media={media}
          selectedMediumId={selectedMediumId}
          onMediumChange={handleMediumChange}
        />

        <TargetDirBrowserView
          listing={listing}
          dirs={dirs}
          totalDirCount={totalDirCount}
          searchQuery={searchQuery}
          loading={listLoading}
          err={err}
          onSearchChange={setSearchQuery}
          onNavigate={handleNavigate}
        />

        {currentPath && (
          <EmbyMetaInspectBanner
            inspect={inspectResult}
            loading={inspectLoading}
            error={inspectErr}
            compact
          />
        )}
      </div>
    </Modal>
  );
}
