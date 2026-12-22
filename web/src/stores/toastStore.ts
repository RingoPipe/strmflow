import { useSyncExternalStore } from 'react';
import { prefersReducedMotion } from '../utils/motion';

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
const MAX_TOASTS = 4;

let nextToastId = 1;
let toastsSnapshot: ToastMsg[] = [];

const listeners = new Set<() => void>();
const autoDismissTimers = new Map<number, ReturnType<typeof setTimeout>>();
const closeTimers = new Map<number, ReturnType<typeof setTimeout>>();
const timerStartedAt = new Map<number, number>();

function emit() {
  for (const listener of listeners) {
    listener();
  }
}

function getDefaultDurationMs(type: ToastType): number {
  return type === 'error' ? TOAST_ERROR_AUTO_DISMISS_MS : TOAST_AUTO_DISMISS_MS;
}

function hasPositiveDuration(options?: NotifyOptions): boolean {
  const override = options?.durationMs;
  return override !== undefined && Number.isFinite(override) && override > 0;
}

function resolvePersistent(type: ToastType, options?: NotifyOptions): boolean {
  if (options?.persistent !== undefined) {
    return options.persistent;
  }
  if (type === 'error') {
    return !hasPositiveDuration(options);
  }
  return false;
}

function resolveDurationMs(type: ToastType, options?: NotifyOptions): number {
  if (hasPositiveDuration(options)) {
    return options!.durationMs!;
  }
  return getDefaultDurationMs(type);
}

function clearAutoDismissTimer(id: number) {
  const autoTimer = autoDismissTimers.get(id);
  if (autoTimer !== undefined) {
    clearTimeout(autoTimer);
    autoDismissTimers.delete(id);
  }
  timerStartedAt.delete(id);
}

function clearToastTimers(id: number) {
  clearAutoDismissTimer(id);
  const closeTimer = closeTimers.get(id);
  if (closeTimer !== undefined) {
    clearTimeout(closeTimer);
    closeTimers.delete(id);
  }
}

function scheduleAutoDismiss(id: number, delayMs: number) {
  clearAutoDismissTimer(id);
  timerStartedAt.set(id, Date.now());
  const autoTimer = setTimeout(() => {
    autoDismissTimers.delete(id);
    timerStartedAt.delete(id);
    dismissToast(id);
  }, delayMs);
  autoDismissTimers.set(id, autoTimer);
}

export function dismissToast(id: number): void {
  clearAutoDismissTimer(id);

  const existing = toastsSnapshot.find((t) => t.id === id);
  if (!existing || existing.closing) {
    return;
  }

  if (prefersReducedMotion()) {
    toastsSnapshot = toastsSnapshot.filter((t) => t.id !== id);
    emit();
    return;
  }

  toastsSnapshot = toastsSnapshot.map((t) =>
    t.id === id ? { ...t, closing: true, paused: false } : t
  );
  emit();

  if (closeTimers.has(id)) {
    return;
  }

  const closeTimer = setTimeout(() => {
    closeTimers.delete(id);
    const next = toastsSnapshot.filter((t) => t.id !== id);
    if (next.length !== toastsSnapshot.length) {
      toastsSnapshot = next;
      emit();
    }
  }, TOAST_CLOSE_ANIMATION_MS);
  closeTimers.set(id, closeTimer);
}

export function pauseToast(id: number): void {
  const existing = toastsSnapshot.find((t) => t.id === id);
  if (!existing || existing.closing || existing.paused || existing.persistent) {
    return;
  }

  const startedAt = timerStartedAt.get(id);
  const elapsed = startedAt !== undefined ? Math.max(0, Date.now() - startedAt) : 0;
  const remainingMs = Math.max(0, existing.remainingMs - elapsed);

  clearAutoDismissTimer(id);

  toastsSnapshot = toastsSnapshot.map((t) =>
    t.id === id ? { ...t, paused: true, remainingMs } : t
  );
  emit();
}

export function resumeToast(id: number): void {
  const existing = toastsSnapshot.find((t) => t.id === id);
  if (!existing || existing.closing || !existing.paused || existing.persistent) {
    return;
  }

  const nextRemainingMs = Math.max(existing.remainingMs, TOAST_RESUME_MIN_MS);
  const wasExtended = nextRemainingMs > existing.remainingMs;

  toastsSnapshot = toastsSnapshot.map((t) =>
    t.id === id
      ? {
          ...t,
          paused: false,
          remainingMs: nextRemainingMs,
          segmentDurationMs: wasExtended ? nextRemainingMs : t.segmentDurationMs,
          progressFrom: wasExtended ? Math.min(1, nextRemainingMs / t.durationMs) : t.progressFrom,
          timerRunId: wasExtended ? t.timerRunId + 1 : t.timerRunId,
        }
      : t
  );
  emit();

  scheduleAutoDismiss(id, nextRemainingMs);
}

export function notify(type: ToastType, text: string, options?: NotifyOptions): number {
  const persistent = resolvePersistent(type, options);
  const durationMs = resolveDurationMs(type, options);

  if (type === 'error') {
    const duplicate = toastsSnapshot.find(
      (t) => t.type === 'error' && !t.closing && t.text === text
    );
    if (duplicate) {
      const nextPersistent = duplicate.persistent || persistent;
      if (nextPersistent) {
        clearAutoDismissTimer(duplicate.id);
      }
      toastsSnapshot = toastsSnapshot.map((t) =>
        t.id === duplicate.id
          ? {
              ...t,
              persistent: nextPersistent,
              paused: nextPersistent ? false : t.paused,
              repeatCount: t.repeatCount + 1,
            }
          : t
      );
      emit();
      return duplicate.id;
    }
  }

  const id = nextToastId++;
  const retained = [...toastsSnapshot];
  while (retained.length >= MAX_TOASTS) {
    const nonErrorIndex = retained.findIndex((t) => t.type !== 'error');
    const evictIndex = nonErrorIndex !== -1 ? nonErrorIndex : 0;
    const [evicted] = retained.splice(evictIndex, 1);
    if (evicted) {
      clearToastTimers(evicted.id);
    }
  }

  toastsSnapshot = [
    ...retained,
    {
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
    },
  ];
  emit();

  if (!persistent) {
    scheduleAutoDismiss(id, durationMs);
  }

  return id;
}

export function clearAllToasts(): void {
  for (const timer of autoDismissTimers.values()) {
    clearTimeout(timer);
  }
  autoDismissTimers.clear();
  timerStartedAt.clear();
  for (const timer of closeTimers.values()) {
    clearTimeout(timer);
  }
  closeTimers.clear();

  if (toastsSnapshot.length > 0) {
    toastsSnapshot = [];
    emit();
  }
}

export function resetToastStore(): void {
  clearAllToasts();
  nextToastId = 1;
}

export function getPendingToastTimerCount(): number {
  return autoDismissTimers.size + closeTimers.size;
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getToasts(): ToastMsg[] {
  return toastsSnapshot;
}

export function useToasts(): ToastMsg[] {
  return useSyncExternalStore(subscribe, getToasts, getToasts);
}
