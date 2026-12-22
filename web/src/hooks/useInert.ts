import { useLayoutEffect, type RefObject } from 'react';

export function useInert(ref: RefObject<HTMLElement | null>, inert: boolean): void {
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    node.inert = inert;
    if (inert) {
      node.setAttribute('inert', '');
      if (node.contains(document.activeElement)) {
        (document.activeElement as HTMLElement).blur();
      }
    } else {
      node.removeAttribute('inert');
    }
  }, [ref, inert]);
}
