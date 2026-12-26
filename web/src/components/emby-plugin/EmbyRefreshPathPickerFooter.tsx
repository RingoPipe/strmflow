import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';

interface EmbyRefreshPathPickerFooterProps {
  currentPath: string;
  listLoading: boolean;
  onClose: () => void;
  onConfirm: () => void;
}

export function EmbyRefreshPathPickerFooter({
  currentPath,
  listLoading,
  onClose,
  onConfirm,
}: EmbyRefreshPathPickerFooterProps) {
  return (
    <div className="flex w-full items-center justify-between gap-2">
      <div className="min-w-0 text-xs font-mono text-ink-muted truncate">
        当前目录：{currentPath || '-'}
      </div>
      <div className="flex items-center gap-2 shrink-0">
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          取消
        </button>
        <button
          type="button"
          disabled={listLoading || !currentPath}
          onClick={onConfirm}
          className={btnPrimaryCls}
        >
          选定此目录
        </button>
      </div>
    </div>
  );
}
