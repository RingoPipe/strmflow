import { describe, expect, it, vi } from 'vitest';
import { registerSessionResetHandler, runSessionResetHandlers } from './sessionResetRegistry';

describe('sessionResetRegistry', () => {
  it('runs registered handlers and stops calling them after unregister', () => {
    const first = vi.fn();
    const second = vi.fn();

    const unregisterFirst = registerSessionResetHandler(first);
    const unregisterSecond = registerSessionResetHandler(second);

    try {
      runSessionResetHandlers();
      expect(first).toHaveBeenCalledTimes(1);
      expect(second).toHaveBeenCalledTimes(1);

      unregisterFirst();
      unregisterFirst();
      runSessionResetHandlers();

      expect(first).toHaveBeenCalledTimes(1);
      expect(second).toHaveBeenCalledTimes(2);
    } finally {
      unregisterFirst();
      unregisterSecond();
    }
  });

  it('isolates handler errors so remaining reset handlers still execute', () => {
    const failing = vi.fn(() => {
      throw new Error('cleanup failed');
    });
    const succeeding = vi.fn();

    const unregisterFailing = registerSessionResetHandler(failing);
    const unregisterSucceeding = registerSessionResetHandler(succeeding);

    try {
      expect(() => runSessionResetHandlers()).not.toThrow();
      expect(failing).toHaveBeenCalledTimes(1);
      expect(succeeding).toHaveBeenCalledTimes(1);
    } finally {
      unregisterFailing();
      unregisterSucceeding();
    }
  });
});
