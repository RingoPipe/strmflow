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

  it('snapshots registered handlers so self-unregistering during reset does not skip subsequent handlers', () => {
    const order: string[] = [];
    let unregisterSelf: () => void = () => {};
    const selfUnregister = vi.fn(() => {
      order.push('first');
      unregisterSelf();
    });
    const second = vi.fn(() => {
      order.push('second');
    });

    unregisterSelf = registerSessionResetHandler(selfUnregister);
    const unregisterSecond = registerSessionResetHandler(second);

    try {
      runSessionResetHandlers();
      expect(order).toEqual(['first', 'second']);

      runSessionResetHandlers();
      expect(selfUnregister).toHaveBeenCalledTimes(1);
      expect(second).toHaveBeenCalledTimes(2);
    } finally {
      unregisterSelf();
      unregisterSecond();
    }
  });
});
