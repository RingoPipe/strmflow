import { useId } from 'react';
import { AlertTriangle, Save } from 'lucide-react';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';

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
  const statusId = useId();
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(dirty);

  if (!mounted) return null;

  const isClosing = state === 'closed';
  const actionsDisabled = saving || isClosing;

  return (
    <div
      role="region"
      aria-label="未保存修改操作栏"
      aria-describedby={statusId}
      aria-busy={saving || undefined}
      aria-hidden={isClosing || undefined}
      data-state={state}
      onAnimationEnd={onAnimationEnd}
      className="sticky bottom-0 pb-[env(safe-area-inset-bottom,0px)] z-20 mt-6 pointer-events-none data-[state=open]:animate-bar-in data-[state=closed]:animate-bar-out"
    >
      <div
        className={`${
          isClosing ? 'pointer-events-none' : 'pointer-events-auto'
        } w-full rounded-xl border border-border-default bg-surface-elevated/95 backdrop-blur-sm shadow-[0_8px_24px_-4px_rgba(15,23,42,0.10)] dark:shadow-[0_8px_24px_-4px_rgba(0,0,0,0.45)] px-3.5 sm:px-5 py-3 flex flex-wrap items-center justify-between gap-3`}
      >
        <div
          id={statusId}
          role="status"
          aria-live="polite"
          aria-atomic="true"
          className="flex items-center gap-2.5 text-[13px] font-medium text-ink-primary min-w-0"
        >
          <span
            aria-hidden="true"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-surface-warning border border-border-warning text-ink-warning"
          >
            <AlertTriangle className="h-4 w-4" />
          </span>
          <span className="truncate" title={message}>
            {message}
          </span>
          {saving && <span className="sr-only">，正在保存中</span>}
        </div>
        <div className="flex items-center gap-2.5 shrink-0">
          <button
            type="button"
            disabled={actionsDisabled}
            onClick={() => {
              if (!actionsDisabled) onDiscard();
            }}
            className={btnSecondaryCls}
          >
            {discardLabel}
          </button>
          <button
            type="button"
            disabled={actionsDisabled}
            aria-busy={saving || undefined}
            onClick={() => {
              if (!actionsDisabled) onSave();
            }}
            className={btnPrimaryCls}
          >
            <Save className="h-3.5 w-3.5" aria-hidden="true" />
            {saving ? '保存中...' : saveLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
