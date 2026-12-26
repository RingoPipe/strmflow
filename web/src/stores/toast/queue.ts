import {
  MAX_TOASTS,
  TOAST_AUTO_DISMISS_MS,
  TOAST_ERROR_AUTO_DISMISS_MS,
  TOAST_RESUME_MIN_MS,
  type NotifyOptions,
  type ToastMsg,
  type ToastType,
} from './types';

export function getDefaultDurationMs(type: ToastType): number {
  return type === 'error' ? TOAST_ERROR_AUTO_DISMISS_MS : TOAST_AUTO_DISMISS_MS;
}

export function hasPositiveDuration(options?: NotifyOptions): boolean {
  const override = options?.durationMs;
  return override !== undefined && Number.isFinite(override) && override > 0;
}

export function resolvePersistent(type: ToastType, options?: NotifyOptions): boolean {
  if (options?.persistent !== undefined) {
    return options.persistent;
  }
  if (type === 'error') {
    return !hasPositiveDuration(options);
  }
  return false;
}

export function resolveDurationMs(type: ToastType, options?: NotifyOptions): number {
  const override = options?.durationMs;
  if (override !== undefined && Number.isFinite(override) && override > 0) {
    return override;
  }
  return getDefaultDurationMs(type);
}

export function findDuplicateErrorToast(
  toasts: readonly ToastMsg[],
  text: string
): ToastMsg | undefined {
  return toasts.find((toast) => toast.type === 'error' && !toast.closing && toast.text === text);
}

export function evictOverflowToasts(
  toasts: readonly ToastMsg[],
  maxToasts: number = MAX_TOASTS
): { retained: ToastMsg[]; evictedIds: number[] } {
  const limit = Number.isFinite(maxToasts) ? Math.max(1, Math.floor(maxToasts)) : MAX_TOASTS;
  const retained = [...toasts];
  const evictedIds: number[] = [];

  while (retained.length > 0 && retained.length >= limit) {
    const nonErrorIndex = retained.findIndex((toast) => toast.type !== 'error');
    const evictIndex = nonErrorIndex !== -1 ? nonErrorIndex : 0;
    const [evicted] = retained.splice(evictIndex, 1);
    if (evicted) {
      evictedIds.push(evicted.id);
    }
  }

  return { retained, evictedIds };
}

export function createToastMessage(
  id: number,
  type: ToastType,
  text: string,
  persistent: boolean,
  durationMs: number
): ToastMsg {
  return {
    id,
    type,
    text,
    closing: false,
    persistent,
    repeatCount: 1,
    durationMs,
    remainingMs: durationMs,
    segmentDurationMs: durationMs,
    progressFrom: 1,
    paused: false,
    timerRunId: 0,
  };
}

export function computeResumedToast(toast: ToastMsg): {
  nextToast: ToastMsg;
  nextRemainingMs: number;
} {
  const nextRemainingMs = Math.max(toast.remainingMs, TOAST_RESUME_MIN_MS);
  const wasExtended = nextRemainingMs > toast.remainingMs;

  return {
    nextRemainingMs,
    nextToast: {
      ...toast,
      paused: false,
      remainingMs: nextRemainingMs,
      segmentDurationMs: wasExtended ? nextRemainingMs : toast.segmentDurationMs,
      progressFrom: wasExtended
        ? Math.min(1, nextRemainingMs / toast.durationMs)
        : toast.progressFrom,
      timerRunId: wasExtended ? toast.timerRunId + 1 : toast.timerRunId,
    },
  };
}
