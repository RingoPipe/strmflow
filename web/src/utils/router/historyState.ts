import type { ModuleTabKey } from '../../types/common';
import { isModuleTabKey } from './routes';

export interface LastHandledPop {
  href: string;
  stateIdx: number | null;
}

const SUPPRESS_POP_TIMEOUT_MS = 150;

let committedHistoryIdx = 0;
let suppressNextPop = false;
let suppressPopTimer: ReturnType<typeof setTimeout> | null = null;
let lastHandledPop: LastHandledPop | null = null;

export function getCommittedHistoryIdx(): number {
  return committedHistoryIdx;
}

export function setCommittedHistoryIdx(idx: number): void {
  if (Number.isFinite(idx)) {
    committedHistoryIdx = idx;
  }
}

export function isSuppressNextPopArmed(): boolean {
  return suppressNextPop;
}

export function clearSuppressNextPop(): void {
  suppressNextPop = false;
  if (suppressPopTimer !== null) {
    clearTimeout(suppressPopTimer);
    suppressPopTimer = null;
  }
}

export function armSuppressNextPop(): void {
  clearSuppressNextPop();
  suppressNextPop = true;
  suppressPopTimer = setTimeout(() => {
    suppressNextPop = false;
    suppressPopTimer = null;
  }, SUPPRESS_POP_TIMEOUT_MS);
}

export function getLastHandledPop(): LastHandledPop | null {
  return lastHandledPop;
}

export function setLastHandledPop(pop: LastHandledPop): void {
  lastHandledPop = pop;
}

export function clearLastHandledPop(): void {
  lastHandledPop = null;
}

export function readHistoryIdx(state: unknown): number | null {
  if (
    typeof state === 'object' &&
    state !== null &&
    !Array.isArray(state) &&
    Object.prototype.hasOwnProperty.call(state, 'historyIdx')
  ) {
    const idx = (state as { historyIdx?: unknown }).historyIdx;
    if (typeof idx === 'number' && Number.isFinite(idx)) {
      return idx;
    }
  }
  return null;
}

export function getCurrentHistoryIdx(): number | null {
  if (typeof window === 'undefined') return null;
  return readHistoryIdx(window.history.state);
}

export function readHistoryTab(state: unknown): ModuleTabKey | null {
  if (
    typeof state === 'object' &&
    state !== null &&
    !Array.isArray(state) &&
    Object.prototype.hasOwnProperty.call(state, 'tab')
  ) {
    const tab = (state as { tab?: unknown }).tab;
    if (typeof tab === 'string' && isModuleTabKey(tab)) {
      return tab;
    }
  }
  return null;
}

export function stampInitialHistoryState(tab: ModuleTabKey): void {
  if (typeof window === 'undefined') return;
  const existingIdx = readHistoryIdx(window.history.state);
  if (existingIdx !== null) {
    committedHistoryIdx = existingIdx;
    return;
  }
  committedHistoryIdx = 0;
  try {
    const rawState = window.history.state;
    const baseState =
      typeof rawState === 'object' && rawState !== null && !Array.isArray(rawState)
        ? (rawState as Record<string, unknown>)
        : {};
    window.history.replaceState({ ...baseState, tab, historyIdx: 0 }, '');
  } catch {
    // Ignore history.replaceState failures in restricted environments
  }
}
