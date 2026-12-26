import type { Rect, Virtualizer } from '@tanstack/react-virtual';

export const DEFAULT_VIRTUAL_INITIAL_RECT: Rect = { width: 800, height: 480 };

/**
 * Observes a scroll container's dimensions via ResizeObserver, ignoring
 * zero-sized rects (e.g. hidden tabs or headless jsdom environments without a
 * layout engine) so the virtualizer keeps its configured initialRect fallback.
 */
export function observeVirtualElementRect<
  TScrollElement extends Element,
  TItemElement extends Element,
>(instance: Virtualizer<TScrollElement, TItemElement>, cb: (rect: Rect) => void) {
  const element = instance.scrollElement;
  if (!element) return;

  const emit = () => {
    const rect = element.getBoundingClientRect();
    const width = Number.isFinite(rect.width) && rect.width > 0 ? rect.width : element.clientWidth;
    const height =
      Number.isFinite(rect.height) && rect.height > 0 ? rect.height : element.clientHeight;
    if (Number.isFinite(height) && height > 0) {
      cb({
        width: Number.isFinite(width) && width > 0 ? width : DEFAULT_VIRTUAL_INITIAL_RECT.width,
        height,
      });
    }
  };

  emit();

  if (typeof ResizeObserver === 'undefined') return;
  const observer = new ResizeObserver(emit);
  observer.observe(element);
  return () => {
    observer.disconnect();
  };
}

/**
 * Measures a virtualized item's height while falling back to estimateSize when
 * layout measurement returns 0 (e.g. headless jsdom or hidden containers),
 * preventing row collapse and infinite resize loops.
 */
export function measureVirtualElement<TScrollElement extends Element, TItemElement extends Element>(
  element: TItemElement,
  entry: ResizeObserverEntry | undefined,
  instance: Virtualizer<TScrollElement, TItemElement>
): number {
  const borderBoxHeight = entry?.borderBoxSize?.[0]?.blockSize;
  const measured =
    typeof borderBoxHeight === 'number' && Number.isFinite(borderBoxHeight) && borderBoxHeight > 0
      ? borderBoxHeight
      : element.getBoundingClientRect().height;
  if (Number.isFinite(measured) && measured > 0) {
    return measured;
  }
  const indexAttr = element.getAttribute('data-index');
  const index = indexAttr !== null && indexAttr.trim() !== '' ? Number(indexAttr) : 0;
  return instance.options.estimateSize(Number.isInteger(index) && index >= 0 ? index : 0);
}
