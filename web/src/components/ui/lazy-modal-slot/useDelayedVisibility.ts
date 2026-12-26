import { useEffect, useState } from 'react';

export function useDelayedVisibility(open: boolean, delayMs: number): boolean {
  const isImmediate = !Number.isFinite(delayMs) || delayMs <= 0;
  const [visible, setVisible] = useState(isImmediate && open);

  useEffect(() => {
    if (!open) {
      setVisible(false);
      return;
    }
    if (isImmediate) {
      setVisible(true);
      return;
    }
    const timer = window.setTimeout(() => {
      setVisible(true);
    }, delayMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [open, delayMs, isImmediate]);

  return open && visible;
}
