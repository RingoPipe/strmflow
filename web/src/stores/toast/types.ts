export type ToastType = 'success' | 'error' | 'info';

export interface NotifyOptions {
  durationMs?: number;
  persistent?: boolean;
}

export interface ToastMsg {
  id: number;
  type: ToastType;
  text: string;
  closing?: boolean;
  persistent: boolean;
  repeatCount: number;
  durationMs: number;
  remainingMs: number;
  segmentDurationMs: number;
  progressFrom: number;
  paused: boolean;
  timerRunId: number;
}

export const TOAST_AUTO_DISMISS_MS = 3400;
export const TOAST_ERROR_AUTO_DISMISS_MS = 8000;
export const TOAST_RESUME_MIN_MS = 1200;
export const TOAST_CLOSE_ANIMATION_MS = 200;
export const MAX_TOASTS = 4;
