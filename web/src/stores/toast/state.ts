import { prefersReducedMotion } from '../../utils/motion';
import {
  computeResumedToast,
  createToastMessage,
  evictOverflowToasts,
  findDuplicateErrorToast,
  resolveDurationMs,
  resolvePersistent,
} from './queue';
import {
  clearAllToastTimers,
  clearAutoDismissTimer,
  clearToastTimers,
  getElapsedSinceStart,
  scheduleAutoDismissTimer,
  scheduleCloseTimer,
} from './timers';
import {
  TOAST_CLOSE_ANIMATION_MS,
  type NotifyOptions,
  type ToastMsg,
  type ToastType,
} from './types';

let nextToastId = 1;
let toastsSnapshot: ToastMsg[] = [];

const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

export function dismissToast(id: number): void {
  clearAutoDismissTimer(id);

  const existing = toastsSnapshot.find((toast) => toast.id === id);
  if (!existing || existing.closing) {
    return;
  }

  if (prefersReducedMotion()) {
    clearToastTimers(id);
    toastsSnapshot = toastsSnapshot.filter((toast) => toast.id !== id);
    emit();
    return;
  }

  toastsSnapshot = toastsSnapshot.map((toast) =>
    toast.id === id ? { ...toast, closing: true, paused: false } : toast
  );
  emit();

  scheduleCloseTimer(id, TOAST_CLOSE_ANIMATION_MS, (toastId) => {
    const next = toastsSnapshot.filter((toast) => toast.id !== toastId);
    if (next.length !== toastsSnapshot.length) {
      toastsSnapshot = next;
      emit();
    }
  });
}

export function pauseToast(id: number): void {
  const existing = toastsSnapshot.find((toast) => toast.id === id);
  if (!existing || existing.closing || existing.paused || existing.persistent) {
    return;
  }

  const elapsed = getElapsedSinceStart(id);
  const remainingMs = Math.max(0, existing.remainingMs - elapsed);

  clearAutoDismissTimer(id);

  toastsSnapshot = toastsSnapshot.map((toast) =>
    toast.id === id ? { ...toast, paused: true, remainingMs } : toast
  );
  emit();
}

export function resumeToast(id: number): void {
  const existing = toastsSnapshot.find((toast) => toast.id === id);
  if (!existing || existing.closing || !existing.paused || existing.persistent) {
    return;
  }

  const { nextToast, nextRemainingMs } = computeResumedToast(existing);

  toastsSnapshot = toastsSnapshot.map((toast) => (toast.id === id ? nextToast : toast));
  emit();

  scheduleAutoDismissTimer(id, nextRemainingMs, dismissToast);
}

export function notify(type: ToastType, text: string, options?: NotifyOptions): number {
  const persistent = resolvePersistent(type, options);
  const durationMs = resolveDurationMs(type, options);

  if (type === 'error') {
    const duplicate = findDuplicateErrorToast(toastsSnapshot, text);
    if (duplicate) {
      const nextPersistent = duplicate.persistent || persistent;
      if (nextPersistent) {
        clearAutoDismissTimer(duplicate.id);
      }
      toastsSnapshot = toastsSnapshot.map((toast) =>
        toast.id === duplicate.id
          ? {
              ...toast,
              persistent: nextPersistent,
              paused: nextPersistent ? false : toast.paused,
              repeatCount: toast.repeatCount + 1,
            }
          : toast
      );
      emit();
      return duplicate.id;
    }
  }

  const id = nextToastId++;
  const { retained, evictedIds } = evictOverflowToasts(toastsSnapshot);
  for (const evictedId of evictedIds) {
    clearToastTimers(evictedId);
  }

  toastsSnapshot = [...retained, createToastMessage(id, type, text, persistent, durationMs)];
  emit();

  if (!persistent) {
    scheduleAutoDismissTimer(id, durationMs, dismissToast);
  }

  return id;
}

export function clearAllToasts(): void {
  clearAllToastTimers();

  if (toastsSnapshot.length > 0) {
    toastsSnapshot = [];
    emit();
  }
}

export function resetToastStore(): void {
  clearAllToasts();
  nextToastId = 1;
}

export function subscribeToasts(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getToasts(): ToastMsg[] {
  return toastsSnapshot;
}
