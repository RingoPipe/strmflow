import type {
  StudioTab,
  StudioViewMode,
  UseTelegramTemplateStudioParams,
} from './studioDraftHelpers';
import { useTelegramStudioActions } from './useTelegramStudioActions';
import { useTelegramStudioDefaults } from './useTelegramStudioDefaults';
import { useTelegramStudioDerivedState } from './useTelegramStudioDerivedState';
import { useTelegramStudioDraftState } from './useTelegramStudioDraftState';
import { useTelegramStudioEditor } from './useTelegramStudioEditor';
import { useTelegramTemplateValidation } from './useTelegramTemplateValidation';

export type { StudioTab, StudioViewMode, UseTelegramTemplateStudioParams };

export function useTelegramTemplateStudio(params: UseTelegramTemplateStudioParams) {
  const {
    open,
    event,
    initialTab,
    telegramConfig,
    editingTemplate,
    startBlank = false,
    onPosterStyleChange,
    onApply,
    onSaveAsTemplate,
    onClose,
  } = params;

  const { preset, eventMeta, scenarios, variables, defaultStd, defaultRich, defaultButtons } =
    useTelegramStudioDefaults(event, telegramConfig);

  const draft = useTelegramStudioDraftState({
    open,
    event,
    eventLabel: eventMeta.label,
    initialTab,
    telegramConfig,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    onPosterStyleChange,
  });

  const { validating, validationError, validation } = useTelegramTemplateValidation({
    open,
    event,
    preset,
    stdDraft: draft.stdDraft,
    richDraft: draft.richDraft,
  });

  const editor = useTelegramStudioEditor({
    currentCode: draft.currentCode,
    setCurrentCode: draft.setCurrentCode,
  });

  const actions = useTelegramStudioActions({
    open,
    event,
    eventLabel: eventMeta.label,
    telegramConfig,
    editingTemplate,
    activeTab: draft.activeTab,
    previewCodeTab: draft.previewCodeTab,
    stdDraft: draft.stdDraft,
    richDraft: draft.richDraft,
    buttonsDraft: draft.buttonsDraft,
    posterStyleDraft: draft.posterStyleDraft,
    templateName: draft.templateName,
    detachedNew: draft.detachedNew,
    defaultStd,
    defaultRich,
    defaultButtons,
    validation,
    setActiveTab: draft.setActiveTab,
    setLastCodeTab: draft.setLastCodeTab,
    setStdDraft: draft.setStdDraft,
    setRichDraft: draft.setRichDraft,
    setButtonsDraft: draft.setButtonsDraft,
    setTemplateName: draft.setTemplateName,
    setShowSaveAsBar: draft.setShowSaveAsBar,
    setDetachedNew: draft.setDetachedNew,
    handleSelectTab: draft.handleSelectTab,
    markClean: draft.markClean,
    onApply,
    onSaveAsTemplate,
    onClose,
  });

  const derived = useTelegramStudioDerivedState({
    open,
    event,
    scenarios,
    variables,
    scenarioKey: draft.scenarioKey,
    activeTab: draft.activeTab,
    previewCodeTab: draft.previewCodeTab,
    currentCode: draft.currentCode,
    stdDraft: draft.stdDraft,
    richDraft: draft.richDraft,
    buttonsDraft: draft.buttonsDraft,
    defaultStd,
    defaultRich,
    defaultButtons,
    validation,
  });

  return {
    eventMeta,
    scenarios,
    activeTab: draft.activeTab,
    previewCodeTab: draft.previewCodeTab,
    viewMode: draft.viewMode,
    setViewMode: draft.setViewMode,
    setScenarioKey: draft.setScenarioKey,
    currentCode: draft.currentCode,
    setCurrentCode: draft.setCurrentCode,
    buttonsDraft: draft.buttonsDraft,
    posterStyleDraft: draft.posterStyleDraft,
    templateName: draft.templateName,
    setTemplateName: draft.setTemplateName,
    showSaveAsBar: draft.showSaveAsBar,
    setShowSaveAsBar: draft.setShowSaveAsBar,
    showVarMenu: draft.showVarMenu,
    setShowVarMenu: draft.setShowVarMenu,
    varMenuContainer: draft.varMenuContainer,
    setVarMenuContainer: draft.setVarMenuContainer,
    showSyntaxHelp: draft.showSyntaxHelp,
    setShowSyntaxHelp: draft.setShowSyntaxHelp,
    transpiling: actions.transpiling,
    testingScenario: actions.testingScenario,
    validating,
    validationError,
    ...derived,
    isDirty: draft.isDirty,
    editorRef: editor.editorRef,
    restoreEditorFocusRef: editor.restoreEditorFocusRef,
    handleSelectTab: draft.handleSelectTab,
    handlePosterStyleSwitch: draft.handlePosterStyleSwitch,
    addButtonRow: draft.addButtonRow,
    addButtonInRow: draft.addButtonInRow,
    updateButtonField: draft.updateButtonField,
    removeButton: draft.removeButton,
    removeButtonRow: draft.removeButtonRow,
    applyEditAtCursor: editor.applyEditAtCursor,
    indentSelection: editor.indentSelection,
    jumpToLine: editor.jumpToLine,
    handleTranspile: actions.handleTranspile,
    handleSendTest: actions.handleSendTest,
    handleResetCurrent: actions.handleResetCurrent,
    handleStartBlank: actions.handleStartBlank,
    handleSaveNamedTemplate: actions.handleSaveNamedTemplate,
    handleSave: actions.handleSave,
  };
}
