import { useEffect, useRef, useSyncExternalStore } from 'react';
import { registerSessionResetHandler } from './sessionResetRegistry';

type Listener = () => void;

const listeners = new Set<Listener>();
let activeSubTitle: string | null = null;
let activeOwner: symbol | null = null;

function emit(): void {
  for (const fn of Array.from(listeners)) {
    fn();
  }
}

export function getPageSubTitle(): string | null {
  return activeSubTitle;
}

export function setPageSubTitle(next: string | null): void {
  activeOwner = null;
  const normalized = next?.trim() || null;
  if (normalized === activeSubTitle) return;
  activeSubTitle = normalized;
  emit();
}

function setOwnedPageSubTitle(owner: symbol, next: string | null): void {
  activeOwner = owner;
  const normalized = next?.trim() || null;
  if (normalized === activeSubTitle) return;
  activeSubTitle = normalized;
  emit();
}

function clearOwnedPageSubTitle(owner: symbol): void {
  if (activeOwner !== owner) return;
  activeOwner = null;
  if (activeSubTitle === null) return;
  activeSubTitle = null;
  emit();
}

registerSessionResetHandler(() => {
  setPageSubTitle(null);
});

export function resetPageSubTitleForTest(): void {
  activeOwner = null;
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
  const ownerRef = useRef<symbol | undefined>(undefined);
  if (!ownerRef.current) {
    ownerRef.current = Symbol('page-sub-title');
  }
  const owner = ownerRef.current;

  useEffect(() => {
    setOwnedPageSubTitle(owner, subTitle ?? null);
  }, [owner, subTitle]);

  useEffect(() => {
    return () => {
      clearOwnedPageSubTitle(owner);
    };
  }, [owner]);
}
