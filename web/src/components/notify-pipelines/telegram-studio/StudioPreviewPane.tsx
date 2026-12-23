import { TelegramRichPreview, type TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  PreviewInlineButton,
  TelegramScenarioSpec,
  TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import { StudioPreviewHeader } from './StudioPreviewHeader';
import type { StudioViewMode } from './useTelegramTemplateStudio';

export { StudioModeBar, type StudioModeBarProps } from './StudioModeBar';
export { StudioSaveAsBar, type StudioSaveAsBarProps } from './StudioSaveAsBar';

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
      <StudioPreviewHeader
        previewCodeTab={previewCodeTab}
        scenarios={scenarios}
        activeScenarioKey={activeScenario.key}
        onSelectScenario={onSelectScenario}
      />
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
