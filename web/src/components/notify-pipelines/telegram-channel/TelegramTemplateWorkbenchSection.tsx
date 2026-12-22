import { memo, useId } from 'react';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types/config';
import { Panel } from '../../ui/Layout';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  TelegramRenderMode,
  TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import { TelegramWorkbenchControls } from './TelegramWorkbenchControls';
import { TelegramWorkbenchEventTabs } from './TelegramWorkbenchEventTabs';
import { TelegramWorkbenchPreviewColumn } from './TelegramWorkbenchPreviewColumn';
import { TelegramWorkbenchSourcePanel } from './TelegramWorkbenchSourcePanel';
import { useTelegramTemplateWorkbench } from './useTelegramTemplateWorkbench';

export interface TelegramTemplateWorkbenchState {
  activeEvent: TelegramTemplateEventKey;
  parseMode: TelegramRenderMode;
  preset: string;
  enableInlineButtons: boolean;
  posterStyle: TelegramPosterStyle;
  customTemplates: Record<string, string>;
  customRichTemplates: Record<string, string>;
  customInlineButtons: Record<string, TelegramInlineButtonTemplate[][]>;
  savedTemplates: TelegramSavedTemplate[];
  activeTemplateIds: Record<string, string>;
}

export interface TelegramTemplateWorkbenchActions {
  onSelectEvent: (event: TelegramTemplateEventKey) => void;
  onParseModeChange: (mode: TelegramRenderMode) => void;
  onPresetChange: (presetId: string) => void;
  onPosterStyleChange: (next: TelegramPosterStyle) => void;
  onOpenStudioForCurrent: () => void;
  onOpenStudioForBlank: () => void;
  onOpenStudioForTemplate: (tpl: TelegramSavedTemplate) => void;
  onApplySavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDuplicateSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDeleteSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onResetEventTemplates: () => void;
  onCopyToken: (token: string) => Promise<void>;
}

export interface TelegramTemplateWorkbenchSectionProps {
  state: TelegramTemplateWorkbenchState;
  actions: TelegramTemplateWorkbenchActions;
}

export const TelegramTemplateWorkbenchSection = memo(function TelegramTemplateWorkbenchSection({
  state,
  actions,
}: TelegramTemplateWorkbenchSectionProps) {
  const eventTabsId = useId();
  const model = useTelegramTemplateWorkbench(state);

  return (
    <Panel title="消息模板与预览">
      <div className="space-y-4">
        <TelegramWorkbenchControls
          parseMode={state.parseMode}
          activeModeHint={model.activeModeMeta.hint}
          preset={state.preset}
          presetDesc={model.presetDesc}
          onParseModeChange={actions.onParseModeChange}
          onPresetChange={actions.onPresetChange}
        />

        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_416px] gap-4 items-stretch">
          <div className="flex flex-col space-y-3 min-w-0">
            <TelegramWorkbenchEventTabs
              eventTabsId={eventTabsId}
              activeEvent={state.activeEvent}
              customTemplates={state.customTemplates}
              customRichTemplates={state.customRichTemplates}
              customInlineButtons={state.customInlineButtons}
              onSelectEvent={actions.onSelectEvent}
              onOpenStudioForBlank={actions.onOpenStudioForBlank}
            />

            <TelegramWorkbenchSourcePanel
              eventTabsId={eventTabsId}
              activeEvent={state.activeEvent}
              eventLabel={model.eventLabel}
              parseMode={state.parseMode}
              presetName={model.presetName}
              hasCustomStd={model.hasCustomStd}
              hasCustomRich={model.hasCustomRich}
              hasCustomInlineButtons={model.hasCustomInlineButtons}
              eventSavedTemplates={model.eventSavedTemplates}
              activeSavedTemplateId={model.activeSavedTemplateId}
              activeSavedTemplate={model.activeSavedTemplate}
              highlightedTemplate={model.highlightedTemplate}
              onResetEventTemplates={actions.onResetEventTemplates}
              onOpenStudioForCurrent={actions.onOpenStudioForCurrent}
              onOpenStudioForBlank={actions.onOpenStudioForBlank}
              onApplySavedTemplate={actions.onApplySavedTemplate}
              onOpenStudioForTemplate={actions.onOpenStudioForTemplate}
              onDuplicateSavedTemplate={actions.onDuplicateSavedTemplate}
              onDeleteSavedTemplate={actions.onDeleteSavedTemplate}
              onCopyToken={actions.onCopyToken}
            />
          </div>

          <TelegramWorkbenchPreviewColumn
            activeEvent={state.activeEvent}
            parseMode={state.parseMode}
            enableInlineButtons={state.enableInlineButtons}
            posterStyle={state.posterStyle}
            scenarioMetas={model.scenarioMetas}
            activeScenarioKey={model.activeScenarioKey}
            activeScenario={model.activeScenario}
            previewHtml={model.previewHtml}
            previewButtons={model.previewButtons}
            onSelectScenario={model.selectScenario}
            onPosterStyleChange={actions.onPosterStyleChange}
          />
        </div>
      </div>
    </Panel>
  );
});
