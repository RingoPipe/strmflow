import React, { useEffect, useRef, useState } from 'react';
import { ChevronRight } from 'lucide-react';
import { useInert } from '../../hooks/useInert';

const COLLAPSIBLE_TRANSITION_FALLBACK_MS = 220;

function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  return Boolean(window.matchMedia('(prefers-reduced-motion: reduce)')?.matches);
}

export interface DisclosureChevronProps {
  expanded: boolean;
  sizeCls?: string;
  className?: string;
}

export function DisclosureChevron({
  expanded,
  sizeCls = 'h-4 w-4',
  className = '',
}: DisclosureChevronProps) {
  return (
    <ChevronRight
      aria-hidden="true"
      className={`shrink-0 transition-transform duration-200 ease-[var(--ease-out-expo)] ${sizeCls} ${
        expanded ? 'rotate-90' : 'rotate-0'
      } ${className}`.trim()}
    />
  );
}

export interface CollapsiblePanelProps {
  open: boolean;
  id?: string;
  className?: string;
  innerClassName?: string;
  children: React.ReactNode;
}

export function CollapsiblePanel({
  open,
  id,
  className = '',
  innerClassName = '',
  children,
}: CollapsiblePanelProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [allowOverflow, setAllowOverflow] = useState(open);

  useInert(containerRef, !open);

  useEffect(() => {
    if (!open) {
      setAllowOverflow(false);
      return;
    }

    if (prefersReducedMotion()) {
      setAllowOverflow(true);
      return;
    }

    const timer = window.setTimeout(() => {
      setAllowOverflow(true);
    }, COLLAPSIBLE_TRANSITION_FALLBACK_MS);

    return () => {
      window.clearTimeout(timer);
    };
  }, [open]);

  const handleTransitionEnd = (event: React.TransitionEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (open) {
      setAllowOverflow(true);
    }
  };

  return (
    <div
      ref={containerRef}
      id={id}
      aria-hidden={!open || undefined}
      data-state={open ? 'open' : 'closed'}
      onTransitionEnd={handleTransitionEnd}
      className={`grid transition-[grid-template-rows,opacity] duration-200 ease-[var(--ease-out-expo)] ${
        open ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0'
      } ${className}`.trim()}
    >
      <div
        className={`min-h-0 ${
          open && allowOverflow ? 'overflow-visible' : 'overflow-hidden'
        } ${innerClassName}`.trim()}
      >
        {children}
      </div>
    </div>
  );
}
