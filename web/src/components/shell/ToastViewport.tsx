import { type CSSProperties, type FocusEvent, memo, useEffect, useRef } from 'react';
import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react';
import {
  clearAllToasts,
  dismissToast,
  pauseToast,
  resumeToast,
  type ToastMsg,
  useToasts,
} from '../../stores/toastStore';

function ToastItem({ toast }: { toast: ToastMsg }) {
  const isHoveredRef = useRef(false);
  const isFocusedRef = useRef(false);

  const handleMouseEnter = () => {
    isHoveredRef.current = true;
    pauseToast(toast.id);
  };

  const handleMouseLeave = () => {
    isHoveredRef.current = false;
    if (!isFocusedRef.current) {
      resumeToast(toast.id);
    }
  };

  const handleFocus = () => {
    isFocusedRef.current = true;
    pauseToast(toast.id);
  };

  const handleBlur = (e: FocusEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
      isFocusedRef.current = false;
      if (!isHoveredRef.current) {
        resumeToast(toast.id);
      }
    }
  };

  const pausedBadgeClasses =
    toast.type === 'error'
      ? 'bg-red-100/80 dark:bg-red-900/60 text-red-700 dark:text-red-200'
      : toast.type === 'success'
        ? 'bg-emerald-100/80 dark:bg-emerald-900/60 text-emerald-700 dark:text-emerald-200'
        : 'bg-slate-100/90 dark:bg-zinc-800/90 text-slate-600 dark:text-zinc-300';

  const progressTrackClasses =
    toast.type === 'error'
      ? 'bg-red-500/15 dark:bg-red-400/15'
      : toast.type === 'success'
        ? 'bg-emerald-600/15 dark:bg-emerald-400/15'
        : 'bg-blue-600/15 dark:bg-blue-400/15';

  const progressBarClasses =
    toast.type === 'error'
      ? 'bg-red-500 dark:bg-red-400'
      : toast.type === 'success'
        ? 'bg-emerald-600 dark:bg-emerald-400'
        : 'bg-blue-600 dark:bg-blue-400';

  const progressStyle = {
    animationDuration: `${toast.segmentDurationMs}ms`,
    animationPlayState: toast.paused || toast.closing ? 'paused' : 'running',
    '--toast-progress-from': String(toast.progressFrom),
  } as CSSProperties;

  return (
    <div
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
      onFocus={handleFocus}
      onBlur={handleBlur}
      data-toast-paused={toast.paused ? 'true' : 'false'}
      className={`relative overflow-hidden pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[13px] shadow-popover backdrop-blur-md ${
        toast.closing ? 'animate-toast-out' : 'animate-toast-in'
      } ${
        toast.type === 'error'
          ? 'bg-red-50/95 dark:bg-red-950/90 border-red-200/90 dark:border-red-800/80 text-red-700 dark:text-red-200'
          : toast.type === 'success'
            ? 'bg-emerald-50/95 dark:bg-emerald-950/90 border-emerald-200/90 dark:border-emerald-800/80 text-emerald-700 dark:text-emerald-200'
            : 'bg-surface-elevated/95 border-slate-200/90 dark:border-zinc-700/90 text-slate-800 dark:text-zinc-100'
      }`}
    >
      {toast.type === 'error' ? (
        <AlertCircle
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-red-500 dark:text-red-400"
        />
      ) : toast.type === 'success' ? (
        <CheckCircle2
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400"
        />
      ) : (
        <Info
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-blue-600 dark:text-blue-400"
        />
      )}
      <span className="flex-1 min-w-0 leading-snug">{toast.text}</span>
      {toast.paused && !toast.closing && (
        <span
          aria-hidden="true"
          className={`shrink-0 self-start mt-0.5 rounded px-1.5 py-0.5 text-[11px] font-medium leading-none ${pausedBadgeClasses}`}
        >
          已暂停
        </span>
      )}
      <button
        type="button"
        aria-label="关闭通知"
        onClick={() => dismissToast(toast.id)}
        className="shrink-0 inline-flex items-center justify-center min-h-[44px] min-w-[44px] -my-2 -mr-2 lg:min-h-6 lg:min-w-6 lg:-my-0.5 lg:-mr-0.5 rounded lg:p-0.5 opacity-60 hover:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-opacity"
      >
        <X className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <div
        aria-hidden="true"
        data-testid="toast-countdown-track"
        className={`toast-countdown-track pointer-events-none absolute inset-x-0 bottom-0 h-0.5 motion-reduce:hidden ${progressTrackClasses}`}
      >
        <div
          key={toast.timerRunId}
          data-testid="toast-countdown-bar"
          className={`toast-countdown-bar h-full w-full ${progressBarClasses}`}
          style={progressStyle}
        />
      </div>
    </div>
  );
}

export const ToastViewport = memo(function ToastViewport() {
  const toasts = useToasts();

  useEffect(() => {
    return () => {
      clearAllToasts();
    };
  }, []);

  const errorToasts = toasts.filter((t) => t.type === 'error');
  const politeToasts = toasts.filter((t) => t.type !== 'error');

  const statusRegionClasses =
    politeToasts.length > 0
      ? errorToasts.length > 0
        ? 'mt-2 flex flex-col gap-2'
        : 'flex flex-col gap-2'
      : '';

  return (
    <div
      data-testid="toast-viewport"
      className="fixed top-4 right-4 sm:right-6 z-[70] flex flex-col w-[calc(100vw-2rem)] max-w-sm pointer-events-none"
    >
      <div
        role="alert"
        aria-live="assertive"
        aria-atomic="false"
        data-testid="toast-alert-region"
        className={errorToasts.length > 0 ? 'flex flex-col gap-2' : ''}
      >
        {errorToasts.map((t) => (
          <ToastItem key={t.id} toast={t} />
        ))}
      </div>
      <div
        role="status"
        aria-live="polite"
        aria-atomic="false"
        data-testid="toast-status-region"
        className={statusRegionClasses}
      >
        {politeToasts.map((t) => (
          <ToastItem key={t.id} toast={t} />
        ))}
      </div>
    </div>
  );
});
