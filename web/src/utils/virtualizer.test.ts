import type { Virtualizer } from '@tanstack/react-virtual';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from './virtualizer';

function makeVirtualizerStub(
  scrollElement: Element | null,
  estimateSize: (index: number) => number = () => 40
) {
  return {
    scrollElement,
    options: { estimateSize },
  } as unknown as Virtualizer<Element, Element>;
}

describe('virtualizer helpers', () => {
  const OriginalResizeObserver = globalThis.ResizeObserver;

  afterEach(() => {
    globalThis.ResizeObserver = OriginalResizeObserver;
    vi.restoreAllMocks();
  });

  it('returns undefined when scrollElement is null', () => {
    const cb = vi.fn();
    const cleanup = observeVirtualElementRect(makeVirtualizerStub(null), cb);
    expect(cleanup).toBeUndefined();
    expect(cb).not.toHaveBeenCalled();
  });

  it('ignores zero-height rects and emits measured rect or width fallback on resize', () => {
    const el = document.createElement('div');
    let rect = { width: 0, height: 0 } as DOMRect;
    vi.spyOn(el, 'getBoundingClientRect').mockImplementation(() => rect);

    let triggerResize: (() => void) | undefined;
    const observe = vi.fn();
    const disconnect = vi.fn();
    globalThis.ResizeObserver = class MockResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        triggerResize = () => cb([], this as unknown as ResizeObserver);
      }
      observe = observe;
      unobserve = vi.fn();
      disconnect = disconnect;
    };

    const cb = vi.fn();
    const cleanup = observeVirtualElementRect(makeVirtualizerStub(el), cb);

    // Initial 0x0 measurement must not emit
    expect(cb).not.toHaveBeenCalled();
    expect(observe).toHaveBeenCalledWith(el);

    // Height > 0 with width === 0 falls back to DEFAULT_VIRTUAL_INITIAL_RECT.width
    rect = { width: 0, height: 320 } as DOMRect;
    triggerResize?.();
    expect(cb).toHaveBeenLastCalledWith({
      width: DEFAULT_VIRTUAL_INITIAL_RECT.width,
      height: 320,
    });

    // Both width and height > 0 emit measured dimensions
    rect = { width: 640, height: 500 } as DOMRect;
    triggerResize?.();
    expect(cb).toHaveBeenLastCalledWith({ width: 640, height: 500 });

    cleanup?.();
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it('falls back to clientWidth/clientHeight and works when ResizeObserver is unavailable', () => {
    const el = document.createElement('div');
    vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({ width: 0, height: 0 } as DOMRect);
    Object.defineProperty(el, 'clientWidth', { value: 720, configurable: true });
    Object.defineProperty(el, 'clientHeight', { value: 410, configurable: true });

    // Simulate environment without ResizeObserver
    // @ts-expect-error testing runtime absence of ResizeObserver
    globalThis.ResizeObserver = undefined;

    const cb = vi.fn();
    const cleanup = observeVirtualElementRect(makeVirtualizerStub(el), cb);
    expect(cb).toHaveBeenCalledWith({ width: 720, height: 410 });
    expect(cleanup).toBeUndefined();
  });

  it('measures element height via borderBoxSize, then getBoundingClientRect, then estimateSize', () => {
    const estimateSize = vi.fn((index: number) => 30 + index * 5);
    const instance = makeVirtualizerStub(null, estimateSize);
    const el = document.createElement('div');
    el.setAttribute('data-index', '3');

    // 1. Prefers ResizeObserverEntry borderBoxSize when positive
    const entry = {
      borderBoxSize: [{ blockSize: 56, inlineSize: 200 }],
    } as unknown as ResizeObserverEntry;
    expect(measureVirtualElement(el, entry, instance)).toBe(56);

    // 2. Falls back to getBoundingClientRect().height when borderBoxSize is missing or 0
    vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({ height: 44 } as DOMRect);
    expect(measureVirtualElement(el, undefined, instance)).toBe(44);
    expect(
      measureVirtualElement(
        el,
        { borderBoxSize: [{ blockSize: 0, inlineSize: 200 }] } as unknown as ResizeObserverEntry,
        instance
      )
    ).toBe(44);

    // 3. Falls back to estimateSize(data-index) when layout height is 0
    vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({ height: 0 } as DOMRect);
    expect(measureVirtualElement(el, undefined, instance)).toBe(45);
    expect(estimateSize).toHaveBeenLastCalledWith(3);

    // 4. Missing or non-numeric data-index defaults to index 0
    el.setAttribute('data-index', 'not-a-number');
    expect(measureVirtualElement(el, undefined, instance)).toBe(30);
    expect(estimateSize).toHaveBeenLastCalledWith(0);

    el.removeAttribute('data-index');
    expect(measureVirtualElement(el, undefined, instance)).toBe(30);
    expect(estimateSize).toHaveBeenLastCalledWith(0);

    el.setAttribute('data-index', '-3');
    expect(measureVirtualElement(el, undefined, instance)).toBe(30);
    expect(estimateSize).toHaveBeenLastCalledWith(0);

    el.setAttribute('data-index', '2.5');
    expect(measureVirtualElement(el, undefined, instance)).toBe(30);
    expect(estimateSize).toHaveBeenLastCalledWith(0);

    el.setAttribute('data-index', 'Infinity');
    expect(measureVirtualElement(el, undefined, instance)).toBe(30);
    expect(estimateSize).toHaveBeenLastCalledWith(0);

    const nanEntry = {
      borderBoxSize: [{ blockSize: Number.NaN, inlineSize: 200 }],
    } as unknown as ResizeObserverEntry;
    expect(measureVirtualElement(el, nanEntry, instance)).toBe(30);
  });
});
