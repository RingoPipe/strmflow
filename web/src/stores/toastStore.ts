import { useSyncExternalStore } from 'react';

export type ToastType = 'success' | 'error' | 'info';

export interface ToastMsg {
  id: number;
  type: ToastType;
  text: string;
  closing?: boolean;
}

export const TOAST_AUTO_DISMISS_MS = 3400;
export const TOAST_CLOSE_ANIMATION_MS = 200;
const MAX_TOASTS = 4;

let nextToastId = 1;
let toastsSnapshot: ToastMsg[] = [];

const listeners = new Set<() => void>();
const autoDismissTimers = new Map<number, ReturnType<typeof setTimeout>>();
const closeTimers = new Map<number, ReturnType<typeof setTimeout>>();

function emit() {
  for (const listener of listeners) {
    listener();
  }
}

function clearToastTimers(id: number) {
  const autoTimer = autoDismissTimers.get(id);
  if (autoTimer !== undefined) {
    clearTimeout(autoTimer);
    autoDismissTimers.delete(id);
  }
  const closeTimer = closeTimers.get(id);
  if (closeTimer !== undefined) {
    clearTimeout(closeTimer);
    closeTimers.delete(id);
  }
}

export function dismissToast(id: number): void {
  const autoTimer = autoDismissTimers.get(id);
  if (autoTimer !== undefined) {
    clearTimeout(autoTimer);
    autoDismissTimers.delete(id);
  }

  const existing = toastsSnapshot.find((t) => t.id === id);
  if (!existing || existing.closing) {
    return;
  }

  toastsSnapshot = toastsSnapshot.map((t) => (t.id === id ? { ...t, closing: true } : t));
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

export function notify(type: ToastType, text: string): number {
  const id = nextToastId++;

  let retained = toastsSnapshot;
  if (retained.length >= MAX_TOASTS) {
    const evictCount = retained.length - (MAX_TOASTS - 1);
    for (let i = 0; i < evictCount; i++) {
      clearToastTimers(retained[i].id);
    }
    retained = retained.slice(evictCount);
  }

  toastsSnapshot = [...retained, { id, type, text, closing: false }];
  emit();

  const autoTimer = setTimeout(() => {
    autoDismissTimers.delete(id);
    dismissToast(id);
  }, TOAST_AUTO_DISMISS_MS);
  autoDismissTimers.set(id, autoTimer);

  return id;
}

export function clearAllToasts(): void {
  for (const timer of autoDismissTimers.values()) {
    clearTimeout(timer);
  }
  autoDismissTimers.clear();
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

function getSnapshot(): ToastMsg[] {
  return toastsSnapshot;
}

export function useToasts(): ToastMsg[] {
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}
