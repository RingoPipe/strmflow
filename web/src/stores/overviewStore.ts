import { useSyncExternalStore } from 'react';
import type { OverviewResp } from '../types/dashboard';

let overviewSnapshot: OverviewResp | null = null;
let overviewSig = '';

const listeners = new Set<() => void>();

function emit() {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

function serializeOverview(ov: OverviewResp | null): string {
  if (!ov) return '';
  const { uptime_seconds: _uptimeSeconds, ...rest } = ov;
  return JSON.stringify(rest);
}

export function setOverviewSnapshot(next: OverviewResp | null): void {
  const nextSig = serializeOverview(next);
  if (nextSig === overviewSig && (next === null) === (overviewSnapshot === null)) {
    return;
  }
  overviewSig = nextSig;
  overviewSnapshot = next;
  emit();
}

export function getOverviewSnapshot(): OverviewResp | null {
  return overviewSnapshot;
}

export function resetOverviewStore(): void {
  if (overviewSnapshot === null && overviewSig === '') {
    return;
  }
  overviewSnapshot = null;
  overviewSig = '';
  emit();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useOverview(): OverviewResp | null {
  return useSyncExternalStore(subscribe, getOverviewSnapshot, getOverviewSnapshot);
}

export type OverviewPrimitive = string | number | boolean | null | undefined;

/**
 * Subscribe to a primitive slice of the overview store.
 *
 * `useSyncExternalStore` compares snapshots with `Object.is`, so `T` is
 * constrained to primitives to prevent callers from returning fresh objects or
 * arrays that would trigger infinite re-renders. For multiple fields, prefer
 * separate primitive selectors or `useOverview()`.
 */
export function useOverviewSelector<T extends OverviewPrimitive>(
  selector: (ov: OverviewResp | null) => T
): T {
  const getSelectedSnapshot = () => selector(overviewSnapshot);
  return useSyncExternalStore(subscribe, getSelectedSnapshot, getSelectedSnapshot);
}
