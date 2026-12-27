import { useEffect, useState } from 'react';
import type React from 'react';

export function useFluidCanvasWidth(
  containerRef: React.RefObject<HTMLElement | null>,
  fallbackWidth: number
): number {
  const [width, setWidth] = useState<number>(fallbackWidth);

  useEffect(() => {
    const node = containerRef.current;
    if (!node) {
      setWidth(fallbackWidth);
      return;
    }

    const measure = (reported?: number) => {
      const next =
        typeof reported === 'number' && Number.isFinite(reported) && reported > 0
          ? reported
          : node.clientWidth > 0
            ? node.clientWidth
            : fallbackWidth;
      setWidth((prev) => (Math.abs(prev - next) >= 1 ? next : prev));
    };

    measure();

    if (typeof ResizeObserver === 'function') {
      const observer = new ResizeObserver((entries) => {
        const entry = entries[entries.length - 1];
        measure(entry?.contentRect?.width);
      });
      observer.observe(node);
      return () => observer.disconnect();
    }

    const onResize = () => measure();
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [containerRef, fallbackWidth]);

  return width;
}
