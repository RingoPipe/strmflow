import { useCallback, useLayoutEffect, useRef } from 'react';

function applyInert(node: HTMLElement, inert: boolean): void {
  node.inert = inert;
  if (inert) {
    node.setAttribute('inert', '');
    if (typeof document !== 'undefined') {
      const active = document.activeElement;
      if (
        active &&
        node.contains(active) &&
        'blur' in active &&
        typeof active.blur === 'function'
      ) {
        active.blur();
      }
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

  useLayoutEffect(() => {
    return () => {
      const node = nodeRef.current;
      if (node) {
        applyInert(node, false);
        nodeRef.current = null;
      }
    };
  }, []);

  return useCallback((node: HTMLElement | null) => {
    const prevNode = nodeRef.current;
    if (prevNode && prevNode !== node) {
      applyInert(prevNode, false);
    }
    nodeRef.current = node;
    if (node) {
      applyInert(node, inertRef.current);
    }
  }, []);
}
