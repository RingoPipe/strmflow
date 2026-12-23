import { CollapsiblePanel } from '../../ui/CollapsiblePanel';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import type { TelegramConfig } from '../types';
import { InlineButtonsEditor } from './InlineButtonsEditor';
import { StudioModeBar, StudioPreviewPane, StudioSaveAsBar } from './StudioPreviewPane';
import {
  TemplateCodeEditor,
  TemplateFormattingToolbar,
  TemplateSyntaxHelp,
} from './TemplateCodeEditor';
import type { useTelegramTemplateStudio } from './useTelegramTemplateStudio';

export type TelegramTemplateStudioState = ReturnType<typeof useTelegramTemplateStudio>;

export interface StudioWorkspaceBodyProps {
  event: TelegramTemplateEventKey;
  telegramConfig: TelegramConfig;
  canSaveAsTemplate: boolean;
  isEditingTemplate: boolean;
  studioTabsId: string;
  syntaxHelpId: string;
  studio: TelegramTemplateStudioState;
}

export function StudioWorkspaceBody({
  event,
  telegramConfig,
  canSaveAsTemplate,
  isEditingTemplate,
  studioTabsId,
  syntaxHelpId,
  studio,
}: StudioWorkspaceBodyProps) {
  return (
    <>
      <StudioModeBar
        studioTabsId={studioTabsId}
        syntaxHelpId={syntaxHelpId}
        activeTab={studio.activeTab}
        stdCustomized={studio.stdCustomized}
        richCustomized={studio.richCustomized}
        buttonsCustomized={studio.buttonsCustomized}
        totalButtonsCount={studio.totalButtonsCount}
        canSaveAsTemplate={canSaveAsTemplate}
        transpiling={studio.transpiling}
        showSyntaxHelp={studio.showSyntaxHelp}
        onSelectTab={studio.handleSelectTab}
        onStartBlank={studio.handleStartBlank}
        onTranspile={() => void studio.handleTranspile()}
        onToggleSyntaxHelp={() => studio.setShowSyntaxHelp((v) => !v)}
      />

      <CollapsiblePanel open={studio.showSyntaxHelp} id={syntaxHelpId} className="shrink-0">
        <TemplateSyntaxHelp />
      </CollapsiblePanel>

      {studio.activeTab !== 'buttons' && (
        <TemplateFormattingToolbar
          previewCodeTab={studio.previewCodeTab}
          viewMode={studio.viewMode}
          showVarMenu={studio.showVarMenu}
          varMenuContainer={studio.varMenuContainer}
          groupedVariables={studio.groupedVariables}
          editorRef={studio.editorRef}
          restoreEditorFocusRef={studio.restoreEditorFocusRef}
          onApplyEdit={studio.applyEditAtCursor}
          onShowVarMenuChange={studio.setShowVarMenu}
          onViewModeChange={studio.setViewMode}
        />
      )}

      <div
        id={`${studioTabsId}-panel`}
        role="tabpanel"
        aria-labelledby={`${studioTabsId}-tab-${studio.activeTab}`}
        className="flex-1 min-h-0 flex flex-col lg:flex-row overflow-hidden"
      >
        {studio.viewMode !== 'preview' && studio.activeTab === 'buttons' && (
          <InlineButtonsEditor
            event={event}
            viewMode={studio.viewMode}
            buttonsDraft={studio.buttonsDraft}
            inlineButtonsDisabled={telegramConfig.enable_inline_buttons === false}
            onAddRow={studio.addButtonRow}
            onAddButtonInRow={studio.addButtonInRow}
            onUpdateField={studio.updateButtonField}
            onRemoveButton={studio.removeButton}
            onRemoveRow={studio.removeButtonRow}
          />
        )}
        {studio.viewMode !== 'preview' && studio.activeTab !== 'buttons' && (
          <TemplateCodeEditor
            mode={studio.activeTab}
            viewMode={studio.viewMode}
            code={studio.currentCode}
            validating={studio.validating}
            validationError={studio.validationError}
            activeErrors={studio.activeErrors}
            activeWarnings={studio.activeWarnings}
            editorRef={studio.editorRef}
            onChange={studio.setCurrentCode}
            onIndentSelection={studio.indentSelection}
            onJumpToLine={studio.jumpToLine}
          />
        )}
        {studio.viewMode !== 'code' && (
          <StudioPreviewPane
            event={event}
            viewMode={studio.viewMode}
            previewCodeTab={studio.previewCodeTab}
            scenarios={studio.scenarios}
            activeScenario={studio.activeScenario}
            livePreviewHtml={studio.livePreviewHtml}
            showEmbyButtons={telegramConfig.enable_inline_buttons !== false}
            previewButtons={studio.previewButtons}
            posterStyleDraft={studio.posterStyleDraft}
            onSelectScenario={studio.setScenarioKey}
            onPosterStyleSwitch={studio.handlePosterStyleSwitch}
          />
        )}
      </div>

      {canSaveAsTemplate && studio.showSaveAsBar && (
        <StudioSaveAsBar
          templateName={studio.templateName}
          isEditing={isEditingTemplate}
          disabled={studio.validating || studio.totalErrors > 0}
          onNameChange={studio.setTemplateName}
          onSaveNamed={studio.handleSaveNamedTemplate}
        />
      )}
      <div ref={studio.setVarMenuContainer} />
    </>
  );
}
