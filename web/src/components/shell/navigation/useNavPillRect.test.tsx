import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ModuleTabKey } from '../../../types/common';
import { buildNavGroups } from '../navConfig';
import { useNavPillRect } from './useNavPillRect';

const NAV_GROUPS = buildNavGroups({ accounts: 1, drives: 1, tasks: 1, approvals: 0 });

function PillHarness({
  activeTab,
  navRect,
  btnRect,
}: {
  activeTab: ModuleTabKey;
  navRect: Partial<DOMRect>;
  btnRect: Partial<DOMRect>;
}) {
  const { navRef, itemRefs, pillRect } = useNavPillRect(activeTab, NAV_GROUPS);

  return (
    <div>
      <nav
        ref={(el) => {
          (navRef as { current: HTMLElement | null }).current = el;
          if (el) {
            el.getBoundingClientRect = () =>
              ({
                top: 0,
                left: 0,
                width: 200,
                height: 400,
                right: 200,
                bottom: 400,
                x: 0,
                y: 0,
                toJSON: () => ({}),
                ...navRect,
              }) as DOMRect;
          }
        }}
      >
        <button
          type="button"
          ref={(el) => {
            itemRefs.current.dashboard = el;
            if (el) {
              el.getBoundingClientRect = () =>
                ({
                  top: 0,
                  left: 0,
                  width: 0,
                  height: 0,
                  right: 0,
                  bottom: 0,
                  x: 0,
                  y: 0,
                  toJSON: () => ({}),
                  ...btnRect,
                }) as DOMRect;
            }
          }}
        >
          仪表盘
        </button>
      </nav>
      <output data-testid="pill-rect">{pillRect ? JSON.stringify(pillRect) : 'null'}</output>
    </div>
  );
}

describe('useNavPillRect', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('measures non-zero button rect relative to nav and re-measures on ResizeObserver', () => {
    let resizeCallback: ResizeObserverCallback | null = null;
    const disconnectSpy = vi.fn();
    const originalRO = globalThis.ResizeObserver;
    globalThis.ResizeObserver = class MockResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        resizeCallback = cb;
      }
      observe() {}
      unobserve() {}
      disconnect() {
        disconnectSpy();
      }
    } as unknown as typeof ResizeObserver;

    try {
      const { unmount } = render(
        <PillHarness
          activeTab="dashboard"
          navRect={{ top: 10, left: 5 }}
          btnRect={{ top: 42, left: 15, width: 180, height: 34 }}
        />
      );

      expect(screen.getByTestId('pill-rect')).toHaveTextContent(
        JSON.stringify({ top: 32, left: 10, width: 180, height: 34 })
      );

      act(() => {
        resizeCallback?.([], {} as ResizeObserver);
      });
      expect(screen.getByTestId('pill-rect')).toHaveTextContent(
        JSON.stringify({ top: 32, left: 10, width: 180, height: 34 })
      );

      unmount();
      expect(disconnectSpy).toHaveBeenCalledTimes(1);
    } finally {
      globalThis.ResizeObserver = originalRO;
    }
  });

  it('clears pillRect when active button has zero dimensions or is missing', () => {
    const { rerender } = render(
      <PillHarness
        activeTab="dashboard"
        navRect={{ top: 0, left: 0 }}
        btnRect={{ top: 10, left: 10, width: 0, height: 0 }}
      />
    );
    expect(screen.getByTestId('pill-rect')).toHaveTextContent('null');

    rerender(
      <PillHarness
        activeTab="settings"
        navRect={{ top: 0, left: 0 }}
        btnRect={{ top: 10, left: 10, width: 100, height: 30 }}
      />
    );
    expect(screen.getByTestId('pill-rect')).toHaveTextContent('null');
  });

  it('re-measures when document.fonts.ready resolves while mounted and skips after unmount', async () => {
    let resolveFonts!: () => void;
    const readyPromise = new Promise<void>((resolve) => {
      resolveFonts = resolve;
    });
    const originalFonts = Object.getOwnPropertyDescriptor(document, 'fonts');
    Object.defineProperty(document, 'fonts', {
      configurable: true,
      value: { ready: readyPromise },
    });

    try {
      const { unmount } = render(
        <PillHarness
          activeTab="dashboard"
          navRect={{ top: 0, left: 0 }}
          btnRect={{ top: 20, left: 8, width: 160, height: 32 }}
        />
      );

      await act(async () => {
        resolveFonts();
        await readyPromise;
      });
      expect(screen.getByTestId('pill-rect')).toHaveTextContent(
        JSON.stringify({ top: 20, left: 8, width: 160, height: 32 })
      );

      unmount();

      // Verify resolving fonts.ready after unmount does not throw or update state.
      let resolveAfterUnmount!: () => void;
      const latePromise = new Promise<void>((resolve) => {
        resolveAfterUnmount = resolve;
      });
      Object.defineProperty(document, 'fonts', {
        configurable: true,
        value: { ready: latePromise },
      });

      const rendered = render(
        <PillHarness
          activeTab="dashboard"
          navRect={{ top: 0, left: 0 }}
          btnRect={{ top: 20, left: 8, width: 160, height: 32 }}
        />
      );
      rendered.unmount();
      await act(async () => {
        resolveAfterUnmount();
        await latePromise;
      });
    } finally {
      if (originalFonts) {
        Object.defineProperty(document, 'fonts', originalFonts);
      } else {
        delete (document as { fonts?: unknown }).fonts;
      }
    }
  });
});
