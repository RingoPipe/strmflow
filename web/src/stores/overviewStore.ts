import { useSyncExternalStore } from 'react';
import type { OverviewResp } from '../types';

let overviewSnapshot: OverviewResp | null = null;
let overviewSig = '';

const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) {
    listener();
  }
}

function serializeOverview(ov: OverviewResp | null): string {
  if (!ov) return '';
  return JSON.stringify(ov);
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
