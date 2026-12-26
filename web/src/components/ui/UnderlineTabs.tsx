import { useId } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import {
  resolvePanelId,
  resolveTabId,
  type UnderlineTabItem,
  type UnderlineTabsProps,
} from './underline-tabs/types';
import { UnderlineTabTrigger } from './underline-tabs/UnderlineTabTrigger';
import { useUnderlineIndicator } from './underline-tabs/useUnderlineIndicator';

export type { UnderlineTabItem };
export { TabPanel } from './underline-tabs/TabPanel';

export function UnderlineTabs<T extends string>({
  tabs,
  active,
  onChange,
  right,
  ariaLabel,
  idPrefix,
}: UnderlineTabsProps<T>) {
  const autoPrefix = useId();
  const resolvedPrefix = idPrefix ?? autoPrefix;
  const { listRef, setTriggerRef, indicator } = useUnderlineIndicator({ active, tabs });
  const hasActiveTab = tabs.some((tab) => tab.key === active);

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
        {tabs.map((tab, idx) => (
          <UnderlineTabTrigger
            key={tab.key}
            tab={tab}
            tabId={resolveTabId(resolvedPrefix, tab.key)}
            panelId={resolvePanelId(resolvedPrefix, tab)}
            isActive={active === tab.key}
            isTabStop={active === tab.key || (!hasActiveTab && idx === 0)}
            indicatorReady={indicator.ready}
            onTriggerRef={setTriggerRef}
          />
        ))}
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
