import * as Tabs from '@radix-ui/react-tabs';
import { FilePlus2, FolderPlus, HelpCircle, RefreshCw } from 'lucide-react';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { DisclosureChevron } from '../../ui/CollapsiblePanel';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnPrimaryCls, inputCls } from '../../ui/styles';
import { TelegramRichPreview, type TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  PreviewInlineButton,
  TelegramScenarioSpec,
  TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import type { StudioTab, StudioViewMode } from './useTelegramTemplateStudio';

const TAB_BASE =
  'inline-flex items-center min-h-[26px] rounded-md px-3 py-1 text-xs font-medium transition-colors';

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
}: {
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
}) {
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
          className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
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
                  ? 'bg-surface-card text-ink-primary shadow-2xs'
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
            className="inline-flex min-h-[28px] items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
          >
            <FilePlus2 className="h-3.5 w-3.5" aria-hidden="true" />
            新建空白
          </button>
        )}
        <button
          type="button"
          disabled={transpiling}
          onClick={onTranspile}
          className="inline-flex min-h-[28px] items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors disabled:opacity-50"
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
          className={`inline-flex min-h-[28px] items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors ${
            showSyntaxHelp
              ? 'border-border-strong bg-surface-subtle text-ink-primary'
              : 'border-border-subtle bg-surface-card text-ink-secondary hover:text-ink-primary'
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

export interface StudioPreviewPaneProps {
  event: TelegramTemplateEventKey;
  viewMode: StudioViewMode;
  previewCodeTab: 'standard' | 'rich';
  scenarios: TelegramScenarioSpec[];
  activeScenario: TelegramScenarioSpec;
  livePreviewHtml: string;
  showEmbyButtons: boolean;
  previewButtons: PreviewInlineButton[][];
  posterStyleDraft: TelegramPosterStyle;
  onSelectScenario: (key: string) => void;
  onPosterStyleSwitch: (next: TelegramPosterStyle) => void;
}

export function StudioPreviewPane({
  event,
  viewMode,
  previewCodeTab,
  scenarios,
  activeScenario,
  livePreviewHtml,
  showEmbyButtons,
  previewButtons,
  posterStyleDraft,
  onSelectScenario,
  onPosterStyleSwitch,
}: StudioPreviewPaneProps) {
  return (
    <div
      className={`flex flex-col min-h-0 overflow-hidden bg-surface-subtle/20 ${
        viewMode === 'split' ? 'lg:w-[44%]' : 'flex-1'
      }`}
    >
      <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4">
        <ToggleButtonGroup
          ariaLabel="预览场景"
          className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
        >
          {scenarios.map((sc) => (
            <ToggleButton
              key={sc.key}
              pressed={activeScenario.key === sc.key}
              onClick={() => onSelectScenario(sc.key)}
              className={`inline-flex min-h-[26px] items-center rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                activeScenario.key === sc.key
                  ? 'bg-surface-card text-ink-primary shadow-2xs'
                  : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              {sc.label}
            </ToggleButton>
          ))}
        </ToggleButtonGroup>
        <span className="text-[11px] font-medium text-ink-muted">
          {previewCodeTab === 'rich' ? 'Telegram Rich 预览' : '普通消息 HTML 预览'}
        </span>
      </div>
      <div className="flex-1 overflow-y-auto p-4">
        <TelegramRichPreview
          htmlText={livePreviewHtml}
          parseMode={previewCodeTab === 'rich' ? 'rich' : 'standard'}
          isEmbyEvent={event === 'emby_event'}
          showEmbyButtons={showEmbyButtons}
          inlineButtons={previewButtons}
          posterStyle={posterStyleDraft}
          onPosterStyleChange={event === 'emby_event' ? onPosterStyleSwitch : undefined}
          scenarioKey={activeScenario.key}
          posterTitle={activeScenario.sampleVars.header_name || activeScenario.sampleVars.title}
          className="min-h-full"
        />
      </div>
    </div>
  );
}

export function StudioSaveAsBar({
  templateName,
  isEditing,
  disabled,
  onNameChange,
  onSaveNamed,
}: {
  templateName: string;
  isEditing: boolean;
  disabled: boolean;
  onNameChange: (name: string) => void;
  onSaveNamed: () => void;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/60 px-4 py-2 sm:px-5">
      <label className="flex flex-1 min-w-[200px] items-center gap-2 text-xs text-ink-secondary">
        <FolderPlus className="h-3.5 w-3.5 text-ink-success shrink-0" aria-hidden="true" />
        <span className="whitespace-nowrap font-medium">模板名称</span>
        <input
          type="text"
          aria-label="自定义模板名称"
          value={templateName}
          onChange={(e) => onNameChange(e.target.value)}
          placeholder="例如：我的 4K 追番画报"
          className={`${inputCls} lg:h-7 lg:text-xs max-w-xs`}
        />
      </label>
      <button type="button" disabled={disabled} onClick={onSaveNamed} className={btnPrimaryCls}>
        {isEditing ? '更新并应用此模板' : '保存为我的模板并应用'}
      </button>
    </div>
  );
}
