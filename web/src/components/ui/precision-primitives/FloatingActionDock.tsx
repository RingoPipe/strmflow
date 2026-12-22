import { useLayoutEffect, useRef } from 'react';
import type React from 'react';
import { createPortal } from 'react-dom';
import { useAnimatedPresence } from '../../../hooks/useAnimatedPresence';
import {
  activeFloatingDocks,
  buildMeasuredFloatingDockPadding,
  getStaticFloatingDockFallback,
  readFloatingDockHeight,
  syncFloatingDockScrollPadding,
} from './floatingDockScrollPadding';

export function FloatingActionDock({
  visible,
  label,
  children,
  className = '',
}: {
  visible: boolean;
  label: string;
  children: React.ReactNode;
  className?: string;
}) {
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(visible);
  const lastChildrenRef = useRef<React.ReactNode>(children);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const dockRef = useRef<HTMLDivElement | null>(null);
  const dockIdRef = useRef<symbol | null>(null);
  if (!dockIdRef.current) {
    dockIdRef.current = Symbol('FloatingActionDock');
  }
  const isClosing = state === 'closed';

  if (visible) {
    lastChildrenRef.current = children;
  }

  useLayoutEffect(() => {
    const node = containerRef.current;
    if (!node) return;
    node.inert = isClosing;
    if (isClosing) {
      node.setAttribute('inert', '');
      if (node.contains(document.activeElement)) {
        (document.activeElement as HTMLElement).blur();
      }
    } else {
      node.removeAttribute('inert');
    }
  }, [isClosing]);

  useLayoutEffect(() => {
    const dockId = dockIdRef.current!;
    const dockNode = dockRef.current;
    if (!visible || !mounted || !dockNode || typeof document === 'undefined') {
      return;
    }

    const publishHeight = (height: number) => {
      activeFloatingDocks.set(
        dockId,
        height > 0 ? buildMeasuredFloatingDockPadding(height) : getStaticFloatingDockFallback()
      );
      syncFloatingDockScrollPadding();
    };

    if (typeof ResizeObserver === 'function') {
      publishHeight(readFloatingDockHeight(dockNode));
      const observer = new ResizeObserver((entries) => {
        const entry = entries[entries.length - 1];
        publishHeight(readFloatingDockHeight(dockNode, entry));
      });
      observer.observe(dockNode);
      return () => {
        observer.disconnect();
        activeFloatingDocks.delete(dockId);
        syncFloatingDockScrollPadding();
      };
    }

    const publishFallback = () => {
      activeFloatingDocks.set(dockId, getStaticFloatingDockFallback());
      syncFloatingDockScrollPadding();
    };

    publishFallback();
    if (typeof window !== 'undefined') {
      window.addEventListener('resize', publishFallback);
    }
    return () => {
      if (typeof window !== 'undefined') {
        window.removeEventListener('resize', publishFallback);
      }
      activeFloatingDocks.delete(dockId);
      syncFloatingDockScrollPadding();
    };
  }, [visible, mounted]);

  if (!mounted || typeof document === 'undefined' || !document.body) return null;

  const renderedChildren = visible ? children : lastChildrenRef.current;

  return createPortal(
    <div
      ref={containerRef}
      aria-hidden={isClosing || undefined}
      className="fixed inset-x-0 bottom-[calc(1rem+env(safe-area-inset-bottom,0px))] z-40 flex justify-center px-3 sm:px-4 pointer-events-none"
    >
      <div
        ref={dockRef}
        role="region"
        aria-label={label}
        data-state={state}
        onAnimationEnd={onAnimationEnd}
        onClickCapture={
          isClosing
            ? (event) => {
                event.preventDefault();
                event.stopPropagation();
              }
            : undefined
        }
        className={`${
          isClosing ? 'pointer-events-none' : 'pointer-events-auto'
        } w-full sm:w-auto max-w-full rounded-xl border border-border-strong bg-surface-card/95 backdrop-blur-md px-3.5 py-2 shadow-popover flex flex-wrap items-center justify-center sm:justify-start gap-2 text-xs data-[state=open]:animate-bar-in data-[state=closed]:animate-bar-out ${className}`.trim()}
      >
        {renderedChildren}
      </div>
    </div>,
    document.body
  );
}
