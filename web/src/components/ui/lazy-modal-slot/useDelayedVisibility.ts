import { useEffect, useState } from 'react';

export function useDelayedVisibility(open: boolean, delayMs: number): boolean {
  const [visible, setVisible] = useState(delayMs <= 0 && open);

  useEffect(() => {
    if (!open) {
      setVisible(false);
      return;
    }
    if (delayMs <= 0) {
      setVisible(true);
      return;
    }
    const timer = window.setTimeout(() => {
      setVisible(true);
    }, delayMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [open, delayMs]);

  return open && visible;
}
