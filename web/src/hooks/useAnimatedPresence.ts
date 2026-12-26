import { useCallback, useEffect, useState } from 'react';
import type React from 'react';
import { prefersReducedMotion } from '../utils/motion';

// 150ms CSS exit animation + 30ms buffer so the fallback timer does not clip the final frame.
export const MODAL_EXIT_DURATION_MS = 180;

export interface UseAnimatedPresenceOptions {
  exitDurationMs?: number;
}

export interface UseAnimatedPresenceResult {
  mounted: boolean;
  state: 'open' | 'closed';
  onAnimationEnd: (event: React.AnimationEvent<HTMLElement>) => void;
}

export function useAnimatedPresence(
  open: boolean,
  options: UseAnimatedPresenceOptions = {}
): UseAnimatedPresenceResult {
  const { exitDurationMs = MODAL_EXIT_DURATION_MS } = options;
  const [shouldRender, setShouldRender] = useState(open);

  useEffect(() => {
    if (open) {
      setShouldRender(true);
      return;
    }

    if (!shouldRender) {
      return;
    }

    if (prefersReducedMotion() || !Number.isFinite(exitDurationMs) || exitDurationMs <= 0) {
      setShouldRender(false);
      return;
    }

    const timer = window.setTimeout(() => {
      setShouldRender(false);
    }, exitDurationMs);

    return () => {
      window.clearTimeout(timer);
    };
  }, [open, shouldRender, exitDurationMs]);

  const onAnimationEnd = useCallback(
    (event: React.AnimationEvent<HTMLElement>) => {
      if (event.target !== event.currentTarget) return;
      if (!open) {
        setShouldRender(false);
      }
    },
    [open]
  );

  return {
    mounted: open || shouldRender,
    state: open ? 'open' : 'closed',
    onAnimationEnd,
  };
}
