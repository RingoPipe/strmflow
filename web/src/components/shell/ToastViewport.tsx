import { memo, useEffect } from 'react';
import { clearAllToasts, useToasts } from '../../stores/toastStore';
import { ToastItem } from './ToastItem';
import { getStatusRegionClasses } from './toastAppearance';

export const ToastViewport = memo(function ToastViewport() {
  const toasts = useToasts();

  useEffect(() => {
    return () => {
      clearAllToasts();
    };
  }, []);

  const errorToasts = toasts.filter((t) => t.type === 'error');
  const politeToasts = toasts.filter((t) => t.type !== 'error');
  const statusRegionClasses = getStatusRegionClasses(errorToasts.length, politeToasts.length);

  return (
    <div
      data-testid="toast-viewport"
      className="fixed top-[calc(1rem+env(safe-area-inset-top,0px))] right-[max(1rem,env(safe-area-inset-right,0px))] sm:right-6 z-[70] flex flex-col w-[calc(100vw-2rem)] max-w-sm pointer-events-none"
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
