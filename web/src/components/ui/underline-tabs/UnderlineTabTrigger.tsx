import * as Tabs from '@radix-ui/react-tabs';
import { AlertCircle } from 'lucide-react';
import { resolveTabErrorLabel, type UnderlineTabItem } from './types';

interface UnderlineTabTriggerProps<T extends string> {
  tab: UnderlineTabItem<T>;
  tabId: string;
  panelId: string;
  isActive: boolean;
  isTabStop: boolean;
  indicatorReady: boolean;
  onTriggerRef: (key: string, el: HTMLButtonElement | null) => void;
}

export function UnderlineTabTrigger<T extends string>({
  tab,
  tabId,
  panelId,
  isActive,
  isTabStop,
  indicatorReady,
  onTriggerRef,
}: UnderlineTabTriggerProps<T>) {
  return (
    <Tabs.Trigger
      ref={(el) => onTriggerRef(tab.key, el)}
      value={tab.key}
      id={tabId}
      tabIndex={isTabStop ? 0 : -1}
      aria-controls={isActive ? panelId : undefined}
      className={`relative shrink-0 whitespace-nowrap min-h-[44px] lg:min-h-0 pb-2.5 pt-1 text-[13px] font-medium transition-colors duration-150 flex items-center gap-1.5 rounded-t ${
        isActive ? 'text-ink-primary font-semibold' : 'text-ink-muted hover:text-ink-primary'
      }`}
    >
      <span>{tab.label}</span>
      {tab.count !== undefined && (
        <span
          className={`rounded-full px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
            isActive
              ? 'bg-surface-accent/10 text-ink-primary dark:bg-white/10'
              : 'bg-surface-badge text-ink-muted'
          }`}
        >
          {tab.count}
        </span>
      )}
      {tab.hasError && (
        <>
          <AlertCircle
            aria-hidden="true"
            data-testid={`underline-tab-error-icon-${tab.key}`}
            className="h-3.5 w-3.5 text-indicator-bad shrink-0"
          />
          <span className="sr-only">（{resolveTabErrorLabel(tab.errorLabel)}）</span>
        </>
      )}
      {!indicatorReady && (
        <span
          aria-hidden="true"
          className={`absolute bottom-0 left-0 right-0 h-0.5 rounded-full transition-all duration-200 ${
            isActive
              ? 'bg-ink-primary opacity-100 scale-x-100'
              : 'bg-transparent opacity-0 scale-x-75'
          }`}
        />
      )}
    </Tabs.Trigger>
  );
}
