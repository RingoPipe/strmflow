import React, { useId } from 'react';
import * as Tabs from '@radix-ui/react-tabs';

export interface UnderlineTabItem<T extends string> {
  key: T;
  label: string;
  count?: number | string;
  hasError?: boolean;
  panelId?: string;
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

  return (
    <Tabs.Root
      value={active}
      onValueChange={(nextValue) => onChange(nextValue as T)}
      activationMode="automatic"
      className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-200/85 dark:border-zinc-800/90"
    >
      <Tabs.List loop aria-label={ariaLabel} className="flex flex-wrap items-center gap-5">
        {tabs.map((t) => {
          const isAct = active === t.key;
          const tabId = `${resolvedPrefix}-tab-${t.key}`;
          const panelId = t.panelId ?? `${resolvedPrefix}-panel-${t.key}`;
          return (
            <Tabs.Trigger
              key={t.key}
              value={t.key}
              id={tabId}
              tabIndex={isAct ? 0 : -1}
              aria-controls={isAct ? panelId : undefined}
              className={`relative min-h-[44px] lg:min-h-0 pb-2.5 pt-1 text-[13px] font-medium transition-colors duration-150 flex items-center gap-1.5 rounded-t ${
                isAct
                  ? 'text-blue-600 dark:text-blue-400 font-semibold'
                  : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              <span>{t.label}</span>
              {t.count !== undefined && (
                <span
                  className={`rounded-full px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                    isAct
                      ? 'bg-blue-50 text-blue-700 dark:bg-blue-950/70 dark:text-blue-300'
                      : 'bg-surface-badge text-ink-badge border border-border-badge/70'
                  }`}
                >
                  {t.count}
                </span>
              )}
              {t.hasError && (
                <span
                  aria-hidden="true"
                  className="h-1.5 w-1.5 rounded-full bg-red-500 dark:bg-red-400 shrink-0"
                />
              )}
              <span
                aria-hidden="true"
                className={`absolute bottom-0 left-0 right-0 h-0.5 rounded-full transition-all duration-200 ${
                  isAct
                    ? 'bg-blue-600 dark:bg-blue-400 opacity-100 scale-x-100'
                    : 'bg-transparent opacity-0 scale-x-75'
                }`}
              />
            </Tabs.Trigger>
          );
        })}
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
    <div id={id} role="tabpanel" aria-labelledby={labelledBy} tabIndex={0} className={className}>
      {children}
    </div>
  );
}
