import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { TelegramRichPreview, type TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  PreviewInlineButton,
  TelegramRenderMode,
  TelegramScenarioSpec,
  TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';

export interface TelegramWorkbenchPreviewColumnProps {
  activeEvent: TelegramTemplateEventKey;
  parseMode: TelegramRenderMode;
  enableInlineButtons: boolean;
  posterStyle: TelegramPosterStyle;
  scenarioMetas: Array<{ key: string; label: string }>;
  activeScenarioKey: string;
  activeScenario: TelegramScenarioSpec | null;
  previewHtml: string;
  previewButtons: PreviewInlineButton[][];
  onSelectScenario: (key: string) => void;
  onPosterStyleChange: (next: TelegramPosterStyle) => void;
}

export function TelegramWorkbenchPreviewColumn({
  activeEvent,
  parseMode,
  enableInlineButtons,
  posterStyle,
  scenarioMetas,
  activeScenarioKey,
  activeScenario,
  previewHtml,
  previewButtons,
  onSelectScenario,
  onPosterStyleChange,
}: TelegramWorkbenchPreviewColumnProps) {
  return (
    <div className="flex flex-col gap-3 min-w-0 h-full">
      <div className="flex items-center justify-between gap-2 min-h-[30px] text-xs font-medium text-ink-muted">
        <span>Telegram 实时预览</span>
        <ToggleButtonGroup
          ariaLabel="预览场景"
          className="inline-flex items-center rounded-md border border-border-subtle bg-surface-canvas p-0.5"
        >
          {scenarioMetas.map((sc) => (
            <ToggleButton
              key={sc.key}
              pressed={activeScenarioKey === sc.key}
              onClick={() => onSelectScenario(sc.key)}
              className={`inline-flex min-h-[24px] items-center rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                activeScenarioKey === sc.key
                  ? 'bg-surface-card text-ink-primary shadow-2xs'
                  : 'text-ink-muted hover:text-ink-primary'
              }`}
            >
              {sc.label}
            </ToggleButton>
          ))}
        </ToggleButtonGroup>
      </div>
      {activeScenario ? (
        <TelegramRichPreview
          htmlText={previewHtml}
          parseMode={parseMode}
          isEmbyEvent={activeEvent === 'emby_event'}
          showEmbyButtons={enableInlineButtons}
          inlineButtons={previewButtons}
          posterStyle={posterStyle}
          onPosterStyleChange={activeEvent === 'emby_event' ? onPosterStyleChange : undefined}
          scenarioKey={activeScenario.key}
          posterTitle={activeScenario.sampleVars.header_name || activeScenario.sampleVars.title}
          compact
          className="flex-1"
        />
      ) : (
        <div
          role="status"
          aria-live="polite"
          className="flex-1 min-h-[260px] flex items-center justify-center rounded-xl border border-border-subtle bg-surface-subtle/35 p-4 text-xs text-ink-muted"
        >
          正在加载预览示例…
        </div>
      )}
    </div>
  );
}
