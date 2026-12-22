import { useCallback, useLayoutEffect, useRef } from 'react';

function applyInert(node: HTMLElement, inert: boolean): void {
  node.inert = inert;
  if (inert) {
    node.setAttribute('inert', '');
    const active = document.activeElement;
    if (active && node.contains(active) && typeof (active as HTMLElement).blur === 'function') {
      (active as HTMLElement).blur();
    }
  } else {
    node.removeAttribute('inert');
  }
}

export function useInert(inert: boolean): (node: HTMLElement | null) => void {
  const nodeRef = useRef<HTMLElement | null>(null);
  const inertRef = useRef(inert);
  inertRef.current = inert;

  useLayoutEffect(() => {
    const node = nodeRef.current;
    if (!node) return;
    applyInert(node, inert);
  }, [inert]);

  return useCallback((node: HTMLElement | null) => {
    nodeRef.current = node;
    if (node) {
      applyInert(node, inertRef.current);
    }
  }, []);
}
