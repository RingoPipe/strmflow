import { memo, useEffect } from 'react';
import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react';
import { clearAllToasts, dismissToast, type ToastMsg, useToasts } from '../../stores/toastStore';

function ToastItem({ toast }: { toast: ToastMsg }) {
  return (
    <div
      className={`pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[13px] shadow-popover backdrop-blur-md ${
        toast.closing ? 'animate-toast-out' : 'animate-toast-in'
      } ${
        toast.type === 'error'
          ? 'bg-red-50/95 dark:bg-red-950/90 border-red-200/90 dark:border-red-800/80 text-red-700 dark:text-red-200'
          : toast.type === 'success'
            ? 'bg-emerald-50/95 dark:bg-emerald-950/90 border-emerald-200/90 dark:border-emerald-800/80 text-emerald-700 dark:text-emerald-200'
            : 'bg-white/95 dark:bg-zinc-900/95 border-slate-200/90 dark:border-zinc-700/90 text-slate-800 dark:text-zinc-100'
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
      <button
        type="button"
        aria-label="关闭通知"
        onClick={() => dismissToast(toast.id)}
        className="shrink-0 inline-flex items-center justify-center min-h-[44px] min-w-[44px] -my-2 -mr-2 lg:min-h-6 lg:min-w-6 lg:-my-0.5 lg:-mr-0.5 rounded lg:p-0.5 opacity-60 hover:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-opacity"
      >
        <X className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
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

  return (
    <div className="fixed top-4 right-4 sm:right-6 z-[70] flex flex-col gap-2 w-[calc(100vw-2rem)] max-w-sm pointer-events-none">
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
        className={politeToasts.length > 0 ? 'flex flex-col gap-2' : ''}
      >
        {politeToasts.map((t) => (
          <ToastItem key={t.id} toast={t} />
        ))}
      </div>
    </div>
  );
});
