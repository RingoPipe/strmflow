const autoDismissTimers = new Map<number, ReturnType<typeof setTimeout>>();
const closeTimers = new Map<number, ReturnType<typeof setTimeout>>();
const timerStartedAt = new Map<number, number>();

export function clearAutoDismissTimer(id: number): void {
  const autoTimer = autoDismissTimers.get(id);
  if (autoTimer !== undefined) {
    clearTimeout(autoTimer);
    autoDismissTimers.delete(id);
  }
  timerStartedAt.delete(id);
}

export function clearToastTimers(id: number): void {
  clearAutoDismissTimer(id);
  const closeTimer = closeTimers.get(id);
  if (closeTimer !== undefined) {
    clearTimeout(closeTimer);
    closeTimers.delete(id);
  }
}

export function scheduleAutoDismissTimer(
  id: number,
  delayMs: number,
  onExpire: (toastId: number) => void
): void {
  clearAutoDismissTimer(id);
  timerStartedAt.set(id, Date.now());
  const autoTimer = setTimeout(() => {
    autoDismissTimers.delete(id);
    timerStartedAt.delete(id);
    onExpire(id);
  }, delayMs);
  autoDismissTimers.set(id, autoTimer);
}

export function scheduleCloseTimer(
  id: number,
  delayMs: number,
  onComplete: (toastId: number) => void
): void {
  if (closeTimers.has(id)) {
    return;
  }

  const closeTimer = setTimeout(() => {
    closeTimers.delete(id);
    onComplete(id);
  }, delayMs);
  closeTimers.set(id, closeTimer);
}

export function getElapsedSinceStart(id: number, now: number = Date.now()): number {
  const startedAt = timerStartedAt.get(id);
  return startedAt !== undefined ? Math.max(0, now - startedAt) : 0;
}

export function clearAllToastTimers(): void {
  for (const timer of autoDismissTimers.values()) {
    clearTimeout(timer);
  }
  autoDismissTimers.clear();
  timerStartedAt.clear();
  for (const timer of closeTimers.values()) {
    clearTimeout(timer);
  }
  closeTimers.clear();
}

export function getPendingToastTimerCount(): number {
  return autoDismissTimers.size + closeTimers.size;
}
