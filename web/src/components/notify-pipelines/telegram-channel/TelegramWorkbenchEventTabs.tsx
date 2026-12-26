import * as Tabs from '@radix-ui/react-tabs';
import { Plus } from 'lucide-react';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import {
  TELEGRAM_TEMPLATE_EVENTS,
  type TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';

export interface TelegramWorkbenchEventTabsProps {
  eventTabsId: string;
  activeEvent: TelegramTemplateEventKey;
  customTemplates: Record<string, string>;
  customRichTemplates: Record<string, string>;
  customInlineButtons: Record<string, TelegramInlineButtonTemplate[][]>;
  onSelectEvent: (event: TelegramTemplateEventKey) => void;
  onOpenStudioForBlank: () => void;
}

export function TelegramWorkbenchEventTabs({
  eventTabsId,
  activeEvent,
  customTemplates,
  customRichTemplates,
  customInlineButtons,
  onSelectEvent,
  onOpenStudioForBlank,
}: TelegramWorkbenchEventTabsProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 min-h-[30px]">
      <Tabs.Root
        value={activeEvent}
        onValueChange={(nextValue) => onSelectEvent(nextValue as TelegramTemplateEventKey)}
        activationMode="automatic"
      >
        <Tabs.List loop aria-label="通知事件类型" className="flex flex-wrap items-center gap-1.5">
          {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
            const isCustom = Boolean(
              customTemplates[ev.key]?.trim() ||
              customRichTemplates[ev.key]?.trim() ||
              customInlineButtons[ev.key] !== undefined
            );
            const isAct = activeEvent === ev.key;
            return (
              <Tabs.Trigger
                key={ev.key}
                value={ev.key}
                id={`${eventTabsId}-tab-${ev.key}`}
                aria-controls={isAct ? `${eventTabsId}-panel` : undefined}
                className={`rounded-md border px-2.5 min-h-[36px] lg:min-h-[28px] py-1 text-xs font-medium transition-colors ${
                  isAct
                    ? 'border-border-info bg-surface-info text-ink-info'
                    : 'border-transparent bg-surface-subtle text-ink-secondary hover:text-ink-primary'
                }`}
              >
                {ev.label}
                {isCustom && (
                  <span aria-hidden="true" className="ml-1 opacity-80">
                    •
                  </span>
                )}
              </Tabs.Trigger>
            );
          })}
        </Tabs.List>
      </Tabs.Root>
      <button
        type="button"
        onClick={onOpenStudioForBlank}
        className="inline-flex min-h-[28px] items-center gap-1 rounded-md border border-dashed border-border-strong bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" />
        新建模板
      </button>
    </div>
  );
}
