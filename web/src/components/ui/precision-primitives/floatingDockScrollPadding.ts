const FLOATING_DOCK_SCROLL_VAR = '--scroll-pad-floating-dock';
const FLOATING_DOCK_GAP_AND_BUFFER_REM = 2;
const FLOATING_DOCK_GAP_AND_BUFFER_PX = 32;
const FLOATING_DOCK_SMALL_VIEWPORT_PX = 640;

export interface FloatingDockMeasurement {
  rankPx: number;
  cssValue: string;
}

export const activeFloatingDocks = new Map<symbol, FloatingDockMeasurement>();

export function getStaticFloatingDockFallback(): FloatingDockMeasurement {
  const isSmallViewport =
    typeof window !== 'undefined' && window.innerWidth < FLOATING_DOCK_SMALL_VIEWPORT_PX;
  if (isSmallViewport) {
    return {
      rankPx: 168,
      cssValue: 'calc(10.5rem + env(safe-area-inset-bottom, 0px))',
    };
  }
  return {
    rankPx: 112,
    cssValue: 'calc(7rem + env(safe-area-inset-bottom, 0px))',
  };
}

export function buildMeasuredFloatingDockPadding(height: number): FloatingDockMeasurement {
  const roundedPx = Math.ceil(height);
  return {
    rankPx: roundedPx + FLOATING_DOCK_GAP_AND_BUFFER_PX,
    cssValue: `calc(${roundedPx}px + ${FLOATING_DOCK_GAP_AND_BUFFER_REM}rem + env(safe-area-inset-bottom, 0px))`,
  };
}

export function readFloatingDockHeight(node: HTMLElement, entry?: ResizeObserverEntry): number {
  if (entry) {
    const borderBox = Array.isArray(entry.borderBoxSize)
      ? entry.borderBoxSize[0]
      : entry.borderBoxSize;
    if (borderBox && typeof borderBox.blockSize === 'number' && borderBox.blockSize > 0) {
      return borderBox.blockSize;
    }
    if (entry.contentRect && entry.contentRect.height > 0) {
      return entry.contentRect.height;
    }
  }
  const rectHeight = node.getBoundingClientRect().height;
  if (rectHeight > 0) return rectHeight;
  return node.offsetHeight;
}

export function syncFloatingDockScrollPadding(): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
  let best: FloatingDockMeasurement | null = null;
  for (const entry of activeFloatingDocks.values()) {
    if (!best || entry.rankPx > best.rankPx) {
      best = entry;
    }
  }
  document.documentElement.style.setProperty(
    FLOATING_DOCK_SCROLL_VAR,
    best ? best.cssValue : '0px'
  );
}
