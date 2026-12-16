import { AlertTriangle, Save } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';

interface UnsavedChangesBarProps {
  dirty: boolean;
  saving?: boolean;
  onDiscard: () => void;
  onSave: () => void;
  message?: string;
  discardLabel?: string;
  saveLabel?: string;
}

export function UnsavedChangesBar({
  dirty,
  saving = false,
  onDiscard,
  onSave,
  message = '当前页面有未保存的修改',
  discardLabel = '放弃修改',
  saveLabel = '保存当前设置',
}: UnsavedChangesBarProps) {
  if (!dirty) return null;

  return (
    <div
      role="region"
      aria-label="未保存修改操作栏"
      className="sticky bottom-0 pb-[env(safe-area-inset-bottom,0px)] z-20 mt-6 pointer-events-none"
    >
      <div className="pointer-events-auto w-full rounded-xl border border-slate-200/90 dark:border-zinc-800 bg-surface-elevated/95 backdrop-blur-sm shadow-[0_8px_24px_-4px_rgba(15,23,42,0.10)] dark:shadow-[0_8px_24px_-4px_rgba(0,0,0,0.45)] px-3.5 sm:px-5 py-3 flex flex-wrap items-center justify-between gap-3">
        <div
          role="status"
          aria-live="polite"
          aria-atomic="true"
          className="flex items-center gap-2.5 text-[13px] font-medium text-slate-700 dark:text-zinc-200 min-w-0"
        >
          <span
            aria-hidden="true"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-amber-50 dark:bg-amber-950/60 border border-amber-200/70 dark:border-amber-800/70 text-amber-600 dark:text-amber-400"
          >
            <AlertTriangle className="h-4 w-4" />
          </span>
          <span className="truncate">{message}</span>
          {saving && <span className="sr-only">，正在保存中</span>}
        </div>
        <div className="flex items-center gap-2.5 shrink-0">
          <button type="button" disabled={saving} onClick={onDiscard} className={btnSecondaryCls}>
            {discardLabel}
          </button>
          <button type="button" disabled={saving} onClick={onSave} className={btnPrimaryCls}>
            <Save className="h-3.5 w-3.5" aria-hidden="true" />
            {saving ? '保存中...' : saveLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
