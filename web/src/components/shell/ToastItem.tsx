import { type FocusEvent, type KeyboardEvent, useRef } from 'react';
import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react';
import { dismissToast, pauseToast, resumeToast, type ToastMsg } from '../../stores/toastStore';
import { getToastProgressStyle, TOAST_VARIANT_STYLES } from './toastAppearance';

function ToastIcon({ type, className }: { type: ToastMsg['type']; className: string }) {
  const iconClass = `h-4 w-4 shrink-0 mt-0.5 ${className}`;
  if (type === 'error') {
    return <AlertCircle aria-hidden="true" className={iconClass} />;
  }
  if (type === 'success') {
    return <CheckCircle2 aria-hidden="true" className={iconClass} />;
  }
  return <Info aria-hidden="true" className={iconClass} />;
}

export function ToastItem({ toast }: { toast: ToastMsg }) {
  const isHoveredRef = useRef(false);
  const isFocusedRef = useRef(false);

  const handleMouseEnter = () => {
    isHoveredRef.current = true;
    if (!toast.closing) {
      pauseToast(toast.id);
    }
  };

  const handleMouseLeave = () => {
    isHoveredRef.current = false;
    if (!isFocusedRef.current && !toast.closing) {
      resumeToast(toast.id);
    }
  };

  const handleFocus = () => {
    isFocusedRef.current = true;
    if (!toast.closing) {
      pauseToast(toast.id);
    }
  };

  const handleBlur = (e: FocusEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
      isFocusedRef.current = false;
      if (!isHoveredRef.current && !toast.closing) {
        resumeToast(toast.id);
      }
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape' && !toast.closing) {
      e.preventDefault();
      dismissToast(toast.id);
    }
  };

  const variant = TOAST_VARIANT_STYLES[toast.type];
  const progressStyle = getToastProgressStyle(toast);

  return (
    <div
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
      onFocus={handleFocus}
      onBlur={handleBlur}
      onKeyDown={handleKeyDown}
      data-toast-paused={toast.paused ? 'true' : 'false'}
      data-toast-persistent={toast.persistent ? 'true' : 'false'}
      className={`relative overflow-hidden pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[13px] shadow-popover backdrop-blur-md ${
        toast.closing ? 'animate-toast-out' : 'animate-toast-in'
      } ${variant.container}`}
    >
      <ToastIcon type={toast.type} className={variant.icon} />
      <span className="flex-1 min-w-0 leading-snug">{toast.text}</span>
      {toast.repeatCount > 1 && (
        <span
          data-testid="toast-repeat-badge"
          aria-label={`重复 ${toast.repeatCount} 次`}
          className="shrink-0 self-start mt-0.5 rounded px-1.5 py-0.5 text-[11px] font-mono font-semibold leading-none bg-surface-danger-hover text-ink-danger tabular-nums"
        >
          ×{toast.repeatCount}
        </span>
      )}
      {!toast.persistent && toast.paused && !toast.closing && (
        <span
          aria-hidden="true"
          className={`shrink-0 self-start mt-0.5 rounded px-1.5 py-0.5 text-[11px] font-medium leading-none ${variant.pausedBadge}`}
        >
          已暂停
        </span>
      )}
      <button
        type="button"
        aria-label="关闭通知"
        onClick={() => dismissToast(toast.id)}
        className="shrink-0 inline-flex items-center justify-center min-h-[44px] min-w-[44px] -my-2 -mr-2 lg:min-h-6 lg:min-w-6 lg:-my-0.5 lg:-mr-0.5 rounded lg:p-0.5 opacity-60 hover:opacity-100 transition-opacity"
      >
        <X className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      {!toast.persistent && (
        <div
          aria-hidden="true"
          data-testid="toast-countdown-track"
          className={`toast-countdown-track pointer-events-none absolute inset-x-0 bottom-0 h-0.5 motion-reduce:hidden ${variant.progressTrack}`}
        >
          <div
            key={toast.timerRunId}
            data-testid="toast-countdown-bar"
            className={`toast-countdown-bar h-full w-full ${variant.progressBar}`}
            style={progressStyle}
          />
        </div>
      )}
    </div>
  );
}
