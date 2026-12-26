import type { KeyboardEvent } from 'react';
import { describe, expect, it, vi } from 'vitest';
import {
  handleCanvasKeyDownEvent,
  type CanvasKeyboardNavigationHandlers,
} from './canvasKeyboardNavigation';

function createKeyEvent(
  key: string,
  options: {
    shiftKey?: boolean;
    target?: EventTarget;
    currentTarget?: EventTarget;
  } = {}
) {
  const host = options.currentTarget ?? document.createElement('div');
  const preventDefault = vi.fn();
  const stopPropagation = vi.fn();
  const event = {
    key,
    shiftKey: options.shiftKey ?? false,
    target: options.target ?? host,
    currentTarget: host,
    preventDefault,
    stopPropagation,
  } as unknown as KeyboardEvent<HTMLDivElement>;
  return { event, preventDefault, stopPropagation };
}

function makeHandlers(
  overrides: Partial<CanvasKeyboardNavigationHandlers> = {}
): CanvasKeyboardNavigationHandlers {
  return {
    hasPendingConnection: false,
    onCancelPendingConnection: vi.fn(),
    onPanBy: vi.fn(),
    onZoomBy: vi.fn(),
    onFitView: vi.fn(),
    ...overrides,
  };
}

describe('handleCanvasKeyDownEvent', () => {
  it('cancels pending connection on Escape even when event bubbles from a child target', () => {
    const handlers = makeHandlers({ hasPendingConnection: true });
    const host = document.createElement('div');
    const child = document.createElement('button');
    const { event, preventDefault, stopPropagation } = createKeyEvent('Escape', {
      target: child,
      currentTarget: host,
    });

    handleCanvasKeyDownEvent(event, handlers);

    expect(preventDefault).toHaveBeenCalledTimes(1);
    expect(stopPropagation).toHaveBeenCalledTimes(1);
    expect(handlers.onCancelPendingConnection).toHaveBeenCalledTimes(1);
    expect(handlers.onPanBy).not.toHaveBeenCalled();
  });

  it('ignores non-Escape keys or Escape without pending connection when target is not currentTarget', () => {
    const handlers = makeHandlers({ hasPendingConnection: false });
    const host = document.createElement('div');
    const child = document.createElement('button');

    for (const key of ['Escape', 'ArrowUp', '+', '0']) {
      const { event, preventDefault } = createKeyEvent(key, {
        target: child,
        currentTarget: host,
      });
      handleCanvasKeyDownEvent(event, handlers);
      expect(preventDefault).not.toHaveBeenCalled();
    }

    expect(handlers.onCancelPendingConnection).not.toHaveBeenCalled();
    expect(handlers.onPanBy).not.toHaveBeenCalled();
    expect(handlers.onZoomBy).not.toHaveBeenCalled();
    expect(handlers.onFitView).not.toHaveBeenCalled();
  });

  it('pans canvas in all four directions with 40px default step and 120px Shift step', () => {
    const handlers = makeHandlers();

    const cases: Array<[string, boolean, [number, number, string]]> = [
      ['ArrowUp', false, [0, 40, '向上平移画布']],
      ['ArrowUp', true, [0, 120, '向上平移画布']],
      ['ArrowDown', false, [0, -40, '向下平移画布']],
      ['ArrowDown', true, [0, -120, '向下平移画布']],
      ['ArrowLeft', false, [40, 0, '向左平移画布']],
      ['ArrowLeft', true, [120, 0, '向左平移画布']],
      ['ArrowRight', false, [-40, 0, '向右平移画布']],
      ['ArrowRight', true, [-120, 0, '向右平移画布']],
    ];

    for (const [key, shiftKey, expected] of cases) {
      const { event, preventDefault } = createKeyEvent(key, { shiftKey });
      handleCanvasKeyDownEvent(event, handlers);
      expect(preventDefault).toHaveBeenCalledTimes(1);
      expect(handlers.onPanBy).toHaveBeenLastCalledWith(...expected);
    }
  });

  it('handles zoom in (+/=), zoom out (-/_), fit view (0), and ignores unrelated keys', () => {
    const handlers = makeHandlers();

    for (const key of ['+', '=']) {
      const { event, preventDefault } = createKeyEvent(key);
      handleCanvasKeyDownEvent(event, handlers);
      expect(preventDefault).toHaveBeenCalledTimes(1);
      expect(handlers.onZoomBy).toHaveBeenLastCalledWith(0.1);
    }

    for (const key of ['-', '_']) {
      const { event, preventDefault } = createKeyEvent(key);
      handleCanvasKeyDownEvent(event, handlers);
      expect(preventDefault).toHaveBeenCalledTimes(1);
      expect(handlers.onZoomBy).toHaveBeenLastCalledWith(-0.1);
    }

    const fit = createKeyEvent('0');
    handleCanvasKeyDownEvent(fit.event, handlers);
    expect(fit.preventDefault).toHaveBeenCalledTimes(1);
    expect(handlers.onFitView).toHaveBeenCalledTimes(1);

    const ignored = createKeyEvent('a');
    handleCanvasKeyDownEvent(ignored.event, handlers);
    expect(ignored.preventDefault).not.toHaveBeenCalled();
  });
});
