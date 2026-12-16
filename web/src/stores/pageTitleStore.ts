import { useEffect, useSyncExternalStore } from 'react';
import { registerSessionResetHandler } from './sessionResetRegistry';

type Listener = () => void;

const listeners = new Set<Listener>();
let activeSubTitle: string | null = null;

function emit(): void {
  listeners.forEach((fn) => fn());
}

export function getPageSubTitle(): string | null {
  return activeSubTitle;
}

export function setPageSubTitle(next: string | null): void {
  const normalized = next?.trim() || null;
  if (normalized === activeSubTitle) return;
  activeSubTitle = normalized;
  emit();
}

registerSessionResetHandler(() => {
  setPageSubTitle(null);
});

export function resetPageSubTitleForTest(): void {
  activeSubTitle = null;
  emit();
}

function subscribePageSubTitle(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function usePageSubTitle(): string | null {
  return useSyncExternalStore(subscribePageSubTitle, getPageSubTitle, getPageSubTitle);
}

export function useSubPageTitle(subTitle?: string | null): void {
  useEffect(() => {
    setPageSubTitle(subTitle ?? null);
  }, [subTitle]);

  useEffect(() => {
    return () => {
      setPageSubTitle(null);
    };
  }, []);
}
