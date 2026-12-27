import * as Tabs from '@radix-ui/react-tabs';
import { FilePlus2, HelpCircle, RefreshCw } from 'lucide-react';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { DisclosureChevron } from '../../ui/CollapsiblePanel';
import type { StudioTab } from './useTelegramTemplateStudio';

const TAB_BASE =
  'inline-flex items-center justify-center h-full rounded-[5px] px-3 text-xs leading-none font-medium transition-colors whitespace-nowrap';

export interface StudioModeBarProps {
  studioTabsId: string;
  syntaxHelpId: string;
  activeTab: StudioTab;
  stdCustomized: boolean;
  richCustomized: boolean;
  buttonsCustomized: boolean;
  totalButtonsCount: number;
  canSaveAsTemplate: boolean;
  transpiling: boolean;
  showSyntaxHelp: boolean;
  onSelectTab: (tab: StudioTab) => void;
  onStartBlank: () => void;
  onTranspile: () => void;
  onToggleSyntaxHelp: () => void;
}

export function StudioModeBar({
  studioTabsId,
  syntaxHelpId,
  activeTab,
  stdCustomized,
  richCustomized,
  buttonsCustomized,
  totalButtonsCount,
  canSaveAsTemplate,
  transpiling,
  showSyntaxHelp,
  onSelectTab,
  onStartBlank,
  onTranspile,
  onToggleSyntaxHelp,
}: StudioModeBarProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/40 px-4 py-2 sm:px-5">
      <Tabs.Root
        value={activeTab}
        onValueChange={(next) => onSelectTab(next as StudioTab)}
        activationMode="automatic"
      >
        <Tabs.List
          loop
          aria-label="模板编辑模式"
          className="inline-flex items-center h-8 max-lg:h-11 rounded-lg border border-border-subtle bg-surface-canvas p-[3px]"
        >
          {(
            [
              { key: 'standard', label: '普通模板', customized: stdCustomized },
              { key: 'rich', label: 'Rich Message', customized: richCustomized },
              { key: 'buttons', label: '底部按钮', customized: buttonsCustomized },
            ] as const
          ).map(({ key, label, customized }) => (
            <Tabs.Trigger
              key={key}
              value={key}
              id={`${studioTabsId}-tab-${key}`}
              aria-controls={activeTab === key ? `${studioTabsId}-panel` : undefined}
              className={`${TAB_BASE} ${
                activeTab === key
                  ? 'bg-surface-card text-ink-primary shadow-card'
                  : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              {label}
              {key === 'buttons' && totalButtonsCount > 0 && (
                <span className="ml-1 text-[10.5px] opacity-70 tabular-nums">
                  ({totalButtonsCount})
                </span>
              )}
              {customized && (
                <>
                  <span
                    aria-hidden="true"
                    data-testid={`studio-tab-customized-${key}`}
                    className="ml-1.5 inline-block h-1.5 w-1.5 rounded-full bg-indicator-good shrink-0"
                  />
                  <span className="sr-only">（已自定义）</span>
                </>
              )}
            </Tabs.Trigger>
          ))}
        </Tabs.List>
      </Tabs.Root>

      <div className="flex flex-wrap items-center gap-2">
        {canSaveAsTemplate && (
          <button
            type="button"
            onClick={onStartBlank}
            className="inline-flex h-8 max-lg:min-h-[44px] items-center justify-center gap-1.5 rounded-lg border border-control-border bg-surface-card px-2.5 text-xs leading-none font-medium text-ink-secondary hover:border-control-border-hover hover:bg-surface-subtle hover:text-ink-primary transition-colors"
          >
            <FilePlus2 className="h-3.5 w-3.5" aria-hidden="true" />
            新建空白
          </button>
        )}
        <button
          type="button"
          disabled={transpiling}
          aria-busy={transpiling}
          onClick={onTranspile}
          className="inline-flex h-8 max-lg:min-h-[44px] items-center justify-center gap-1.5 rounded-lg border border-control-border bg-surface-card px-2.5 text-xs leading-none font-medium text-ink-secondary hover:border-control-border-hover hover:bg-surface-subtle hover:text-ink-primary transition-colors disabled:opacity-50"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${transpiling ? 'animate-spin' : ''}`}
            aria-hidden="true"
          />
          按普通模板重新转译
        </button>
        <DisclosureButton
          expanded={showSyntaxHelp}
          controlsId={syntaxHelpId}
          onClick={onToggleSyntaxHelp}
          className={`inline-flex h-8 max-lg:min-h-[44px] items-center justify-center gap-1 rounded-lg border px-2.5 text-xs leading-none font-medium transition-colors ${
            showSyntaxHelp
              ? 'border-border-strong bg-surface-subtle text-ink-primary'
              : 'border-control-border bg-surface-card text-ink-secondary hover:border-control-border-hover hover:text-ink-primary'
          }`}
        >
          <HelpCircle className="h-3.5 w-3.5" aria-hidden="true" />
          语法说明
          <DisclosureChevron expanded={showSyntaxHelp} sizeCls="h-3.5 w-3.5" />
        </DisclosureButton>
      </div>
    </div>
  );
}
