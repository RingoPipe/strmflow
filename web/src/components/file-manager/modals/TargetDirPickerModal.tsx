import { Loader2 } from 'lucide-react';
import { FieldSelect, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, selectCls } from '../../ui/styles';
import { TargetDirBrowserView } from './target-dir-picker/TargetDirBrowserView';
import type { TargetDirPickerModalProps } from './target-dir-picker/targetDirPickerTypes';
import { useTargetDirPicker } from './target-dir-picker/useTargetDirPicker';

export function TargetDirPickerModal({
  open = true,
  action,
  itemCount,
  media,
  initialMediumId,
  onClose,
  onConfirm,
}: TargetDirPickerModalProps) {
  const {
    selectedMediumId,
    activeMedium,
    listing,
    loading,
    submitting,
    err,
    listingMatchesMedium,
    searchQuery,
    setSearchQuery,
    totalDirCount,
    dirs,
    handleMediumChange,
    handleNavigate,
    handleConfirm,
  } = useTargetDirPicker({ media, initialMediumId, onClose, onConfirm });

  return (
    <Modal
      open={open}
      title={`${action === 'move' ? '移动' : '复制'} ${itemCount} 个项目到目标位置`}
      widthCls="max-w-2xl"
      onClose={() => !submitting && onClose()}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div className="text-xs font-mono text-ink-muted truncate">
            目标：{listingMatchesMedium && listing ? listing.current_path : '-'}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={onClose}
              disabled={submitting}
              className={btnSecondaryCls}
            >
              取消
            </button>
            <button
              type="button"
              disabled={submitting || loading || !listingMatchesMedium || activeMedium?.read_only}
              onClick={() => void handleConfirm()}
              className={btnPrimaryCls}
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              确定{action === 'move' ? '移动' : '复制'}到此目录
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3">
        <FormField label="目标存储介质">
          <FieldSelect
            value={selectedMediumId}
            onChange={(e) => handleMediumChange(e.target.value)}
            className={selectCls}
          >
            {media.map((m) => (
              <option key={m.id} value={m.id} disabled={m.read_only}>
                {m.medium === 'gdrive' ? '[网盘] ' : '[本地] '}
                {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
              </option>
            ))}
          </FieldSelect>
        </FormField>

        <TargetDirBrowserView
          listing={listing}
          dirs={dirs}
          totalDirCount={totalDirCount}
          searchQuery={searchQuery}
          loading={loading}
          err={err}
          onSearchChange={setSearchQuery}
          onNavigate={handleNavigate}
        />
      </div>
    </Modal>
  );
}
