import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import { AlertCircle } from 'lucide-react';

export interface UnderlineTabItem<T extends string> {
  key: T;
  label: string;
  count?: number | string;
  hasError?: boolean;
  errorLabel?: string;
  panelId?: string;
}

interface IndicatorGeometry {
  left: number;
  width: number;
  ready: boolean;
}

export function UnderlineTabs<T extends string>({
  tabs,
  active,
  onChange,
  right,
  ariaLabel,
  idPrefix,
}: {
  tabs: UnderlineTabItem<T>[];
  active: T;
  onChange: (k: T) => void;
  right?: React.ReactNode;
  ariaLabel: string;
  idPrefix?: string;
}) {
  const autoPrefix = useId();
  const resolvedPrefix = idPrefix ?? autoPrefix;
  const listRef = useRef<HTMLDivElement | null>(null);
  const triggerRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const [indicator, setIndicator] = useState<IndicatorGeometry>({
    left: 0,
    width: 0,
    ready: false,
  });

  const measureIndicator = useCallback(() => {
    const activeEl = triggerRefs.current.get(active);
    const width = activeEl?.offsetWidth ?? 0;
    if (!listRef.current || !activeEl || width <= 0) {
      setIndicator((prev) => (prev.ready ? { left: 0, width: 0, ready: false } : prev));
      return;
    }
    const left = activeEl.offsetLeft;
    setIndicator((prev) =>
      prev.ready && prev.left === left && prev.width === width ? prev : { left, width, ready: true }
    );
  }, [active]);

  useLayoutEffect(() => {
    measureIndicator();
  }, [measureIndicator, tabs]);

  useEffect(() => {
    const listEl = listRef.current;
    if (!listEl || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      measureIndicator();
    });
    observer.observe(listEl);
    const activeEl = triggerRefs.current.get(active);
    if (activeEl) {
      observer.observe(activeEl);
    }
    return () => observer.disconnect();
  }, [active, measureIndicator]);

  useEffect(() => {
    const listEl = listRef.current;
    const activeEl = triggerRefs.current.get(active);
    if (!listEl || !activeEl) return;
    if (listEl.scrollWidth <= listEl.clientWidth) return;
    const itemLeft = activeEl.offsetLeft;
    const itemRight = itemLeft + activeEl.offsetWidth;
    if (itemLeft < listEl.scrollLeft) {
      listEl.scrollLeft = itemLeft;
    } else if (itemRight > listEl.scrollLeft + listEl.clientWidth) {
      listEl.scrollLeft = itemRight - listEl.clientWidth;
    }
  }, [active]);

  return (
    <Tabs.Root
      value={active}
      onValueChange={(nextValue) => onChange(nextValue as T)}
      activationMode="automatic"
      className="w-full min-w-0 max-w-full flex flex-wrap items-center justify-between gap-3 border-b border-border-default"
    >
      <Tabs.List
        ref={listRef}
        loop
        aria-label={ariaLabel}
        className="relative flex flex-nowrap items-center gap-4 sm:gap-5 overflow-x-auto sf-no-scrollbar sf-tabs-fade w-full sm:w-auto min-w-0 max-w-full"
      >
        {tabs.map((t) => {
          const isAct = active === t.key;
          const tabId = `${resolvedPrefix}-tab-${t.key}`;
          const panelId = t.panelId ?? `${resolvedPrefix}-panel-${t.key}`;
          return (
            <Tabs.Trigger
              key={t.key}
              ref={(el) => {
                if (el) {
                  triggerRefs.current.set(t.key, el);
                } else {
                  triggerRefs.current.delete(t.key);
                }
              }}
              value={t.key}
              id={tabId}
              tabIndex={isAct ? 0 : -1}
              aria-controls={isAct ? panelId : undefined}
              className={`relative shrink-0 whitespace-nowrap min-h-[44px] lg:min-h-0 pb-2.5 pt-1 text-[13px] font-medium transition-colors duration-150 flex items-center gap-1.5 rounded-t ${
                isAct ? 'text-ink-primary font-semibold' : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              <span>{t.label}</span>
              {t.count !== undefined && (
                <span
                  className={`rounded-full px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                    isAct
                      ? 'bg-surface-accent/10 text-ink-primary dark:bg-white/10'
                      : 'bg-surface-badge text-ink-muted'
                  }`}
                >
                  {t.count}
                </span>
              )}
              {t.hasError && (
                <>
                  <AlertCircle
                    aria-hidden="true"
                    data-testid={`underline-tab-error-icon-${t.key}`}
                    className="h-3.5 w-3.5 text-indicator-bad shrink-0"
                  />
                  <span className="sr-only">（{t.errorLabel?.trim() || '存在错误'}）</span>
                </>
              )}
              {!indicator.ready && (
                <span
                  aria-hidden="true"
                  className={`absolute bottom-0 left-0 right-0 h-0.5 rounded-full transition-all duration-200 ${
                    isAct
                      ? 'bg-ink-primary opacity-100 scale-x-100'
                      : 'bg-transparent opacity-0 scale-x-75'
                  }`}
                />
              )}
            </Tabs.Trigger>
          );
        })}
        {indicator.ready && (
          <span
            aria-hidden="true"
            data-testid="underline-tabs-indicator"
            style={{
              width: `${indicator.width}px`,
              transform: `translate3d(${indicator.left}px, 0, 0)`,
            }}
            className="pointer-events-none absolute bottom-0 left-0 h-0.5 rounded-full bg-ink-primary transition-[transform,width] duration-[240ms] ease-[var(--ease-spring)]"
          />
        )}
      </Tabs.List>
      {right && <div className="pb-2 flex items-center gap-2">{right}</div>}
    </Tabs.Root>
  );
}

export function TabPanel({
  id,
  labelledBy,
  hidden = false,
  className = '',
  children,
}: {
  id: string;
  labelledBy?: string;
  hidden?: boolean;
  className?: string;
  children?: React.ReactNode;
}) {
  if (hidden) return null;
  return (
    <div
      key={id}
      id={id}
      role="tabpanel"
      aria-labelledby={labelledBy}
      tabIndex={0}
      className={`min-w-0 w-full max-w-full animate-tab-enter ${className}`.trim()}
    >
      {children}
    </div>
  );
}
