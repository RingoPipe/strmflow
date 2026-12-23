import type { CSSProperties } from 'react';
import type { ToastMsg, ToastType } from '../../stores/toastStore';

export interface ToastVariantStyles {
  container: string;
  icon: string;
  pausedBadge: string;
  progressTrack: string;
  progressBar: string;
}

export const TOAST_VARIANT_STYLES: Record<ToastType, ToastVariantStyles> = {
  error: {
    container: 'bg-surface-danger/95 border-border-danger text-ink-danger',
    icon: 'text-red-500 dark:text-red-400',
    pausedBadge: 'bg-red-100/80 dark:bg-red-900/60 text-red-700 dark:text-red-200',
    progressTrack: 'bg-red-500/15 dark:bg-red-400/15',
    progressBar: 'bg-red-500 dark:bg-red-400',
  },
  success: {
    container: 'bg-surface-success/95 border-border-success text-ink-success',
    icon: 'text-emerald-600 dark:text-emerald-400',
    pausedBadge: 'bg-emerald-100/80 dark:bg-emerald-900/60 text-emerald-700 dark:text-emerald-200',
    progressTrack: 'bg-emerald-600/15 dark:bg-emerald-400/15',
    progressBar: 'bg-emerald-600 dark:bg-emerald-400',
  },
  info: {
    container: 'bg-surface-elevated/95 border-border-default text-ink-primary',
    icon: 'text-ink-success',
    pausedBadge: 'bg-surface-subtle text-ink-secondary',
    progressTrack: 'bg-surface-subtle',
    progressBar: 'bg-ink-secondary',
  },
};

export function getToastProgressStyle(
  toast: Pick<ToastMsg, 'segmentDurationMs' | 'paused' | 'closing' | 'progressFrom'>
): CSSProperties {
  return {
    animationDuration: `${toast.segmentDurationMs}ms`,
    animationPlayState: toast.paused || toast.closing ? 'paused' : 'running',
    '--toast-progress-from': String(toast.progressFrom),
  } as CSSProperties;
}

export function getStatusRegionClasses(errorCount: number, politeCount: number): string {
  if (politeCount <= 0) return '';
  return errorCount > 0 ? 'mt-2 flex flex-col gap-2' : 'flex flex-col gap-2';
}
