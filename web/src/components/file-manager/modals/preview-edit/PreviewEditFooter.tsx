import { Loader2, Save } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../../ui/styles';

export interface PreviewEditFooterProps {
  path: string;
  canEdit: boolean;
  canSave: boolean;
  saving: boolean;
  onRequestClose: () => void;
  onSave: () => void;
}

export function PreviewEditFooter({
  path,
  canEdit,
  canSave,
  saving,
  onRequestClose,
  onSave,
}: PreviewEditFooterProps) {
  return (
    <div className="flex w-full items-center justify-between gap-2">
      <span className="text-xs font-mono text-ink-muted truncate">{path}</span>
      <div className="flex items-center gap-2 shrink-0">
        <button
          type="button"
          onClick={onRequestClose}
          disabled={saving}
          className={btnSecondaryCls}
        >
          关闭
        </button>
        {canEdit && (
          <button
            type="button"
            onClick={onSave}
            disabled={saving || !canSave}
            className={btnPrimaryCls}
          >
            {saving ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <Save className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            保存修改
          </button>
        )}
      </div>
    </div>
  );
}
