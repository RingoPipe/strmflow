import { useId } from 'react';
import { Code2, FolderPlus, RotateCcw, Send } from 'lucide-react';
import { CollapsiblePanel } from '../ui/CollapsiblePanel';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { Modal } from '../ui/Modal';
import { InlineButtonsEditor } from './telegram-studio/InlineButtonsEditor';
import {
  StudioModeBar,
  StudioPreviewPane,
  StudioSaveAsBar,
} from './telegram-studio/StudioPreviewPane';
import {
  TemplateCodeEditor,
  TemplateFormattingToolbar,
  TemplateSyntaxHelp,
} from './telegram-studio/TemplateCodeEditor';
import {
  useTelegramTemplateStudio,
  type UseTelegramTemplateStudioParams,
} from './telegram-studio/useTelegramTemplateStudio';

export function TelegramTemplateStudioModal(props: UseTelegramTemplateStudioParams) {
  const { open, event, telegramConfig, editingTemplate, onSaveAsTemplate, onClose } = props;
  const studio = useTelegramTemplateStudio(props);
  const studioTabsId = useId();
  const syntaxHelpId = useId();

  return (
    <Modal
      open={open}
      dirty={studio.isDirty}
      busy={studio.transpiling || studio.testingScenario !== ''}
      title="通知模板工作台"
      subtitle={`${studio.eventMeta.label} · ${studio.eventMeta.subtitle}`}
      headerIcon={
        <span className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-surface-subtle text-ink-primary">
          <Code2 className="h-4.5 w-4.5" aria-hidden="true" />
        </span>
      }
      closeLabel="关闭模板工作台"
      widthCls="max-w-[1240px]"
      heightCls="sf-h-viewport sm:sf-h-90vh sm:max-h-[860px]"
      radiusCls="rounded-none sm:rounded-2xl"
      bodyClassName="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden"
      footerClassName="shrink-0 flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/40 px-4 py-3 sm:px-5"
      onClose={onClose}
      onEscapeKeyDown={(e) => {
        if (studio.showVarMenu) {
          e.preventDefault();
          studio.setShowVarMenu(false);
          return;
        }
        if (studio.showSyntaxHelp) {
          e.preventDefault();
          studio.setShowSyntaxHelp(false);
        }
      }}
      footer={({ requestClose }) =>
        open ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {studio.scenarios.map((sc) => (
                <button
                  key={sc.key}
                  type="button"
                  disabled={studio.testingScenario !== ''}
                  onClick={() => void studio.handleSendTest(sc.key)}
                  className={btnSecondaryCls}
                >
                  <Send className="h-3.5 w-3.5" aria-hidden="true" />
                  {studio.testingScenario === sc.key ? '发送中...' : `测试 · ${sc.label}`}
                </button>
              ))}
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {onSaveAsTemplate && !studio.showSaveAsBar && (
                <button
                  type="button"
                  onClick={() => {
                    if (!studio.templateName.trim()) {
                      studio.setTemplateName(`${studio.eventMeta.label} · 自定义模板`);
                    }
                    studio.setShowSaveAsBar(true);
                  }}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1.5 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                >
                  <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
                  另存为模板
                </button>
              )}
              <button
                type="button"
                onClick={studio.handleResetCurrent}
                className="inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
              >
                <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
                恢复预设
              </button>
              <button type="button" onClick={requestClose} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={studio.validating || studio.totalErrors > 0}
                onClick={studio.handleSave}
                className={btnPrimaryCls}
              >
                应用模板
              </button>
            </div>
          </>
        ) : undefined
      }
    >
      {open ? (
        <>
          <StudioModeBar
            studioTabsId={studioTabsId}
            syntaxHelpId={syntaxHelpId}
            activeTab={studio.activeTab}
            stdCustomized={studio.stdCustomized}
            richCustomized={studio.richCustomized}
            buttonsCustomized={studio.buttonsCustomized}
            totalButtonsCount={studio.totalButtonsCount}
            canSaveAsTemplate={Boolean(onSaveAsTemplate)}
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

          {onSaveAsTemplate && studio.showSaveAsBar && (
            <StudioSaveAsBar
              templateName={studio.templateName}
              isEditing={Boolean(editingTemplate)}
              disabled={studio.validating || studio.totalErrors > 0}
              onNameChange={studio.setTemplateName}
              onSaveNamed={studio.handleSaveNamedTemplate}
            />
          )}
          <div ref={studio.setVarMenuContainer} />
        </>
      ) : null}
    </Modal>
  );
}
