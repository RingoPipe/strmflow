import { useMemo } from 'react';
import type { TelegramTemplateDiagnostic } from '../../../api/integrations';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_TEMPLATE_EVENTS,
  getDefaultInlineButtons,
  getPresetTemplate,
  inlineButtonsEqual,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
} from '../telegramTemplateHelpers';
import {
  groupTemplateVariables,
  sanitizeButtonsDraft,
  type StudioTab,
  type StudioViewMode,
  type UseTelegramTemplateStudioParams,
} from './studioDraftHelpers';
import { useTelegramStudioActions } from './useTelegramStudioActions';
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
  const preset = telegramConfig.template_preset || 'compact';
  const eventMeta =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === event) ?? TELEGRAM_TEMPLATE_EVENTS[0];
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const variables = TELEGRAM_EVENT_VARIABLES[event];

  const defaultStd = useMemo(() => getPresetTemplate(preset, event, 'standard'), [preset, event]);
  const defaultRich = useMemo(() => getPresetTemplate(preset, event, 'rich'), [preset, event]);
  const defaultButtons = useMemo(() => getDefaultInlineButtons(event), [event]);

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

  const groupedVariables = useMemo(() => groupTemplateVariables(variables), [variables]);
  const activeScenario = useMemo(
    () => scenarios.find((s) => s.key === draft.scenarioKey) ?? scenarios[0],
    [scenarios, draft.scenarioKey]
  );

  const livePreviewHtml = useMemo(() => {
    const remote = validation?.previews?.find((p) => p.scenario === activeScenario.key);
    if (remote) return draft.previewCodeTab === 'rich' ? remote.rich_html : remote.standard_html;
    return renderTelegramTemplatePreview(draft.currentCode, event, activeScenario.key);
  }, [validation, activeScenario, draft.previewCodeTab, draft.currentCode, event]);

  const activeErrors = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation
        ? []
        : draft.activeTab === 'rich'
          ? validation.rich_errors
          : validation.standard_errors,
    [validation, draft.activeTab]
  );
  const activeWarnings = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation
        ? []
        : validation.warnings.filter((w) => !w.target || w.target === draft.activeTab),
    [validation, draft.activeTab]
  );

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
    activeErrors,
    activeWarnings,
    groupedVariables,
    activeScenario,
    livePreviewHtml,
    previewButtons: open
      ? resolveInlineButtonsPreview(draft.buttonsDraft, event, activeScenario.key)
      : [],
    stdCustomized: draft.stdDraft.trim() !== defaultStd.trim(),
    richCustomized: draft.richDraft.trim() !== defaultRich.trim(),
    buttonsCustomized: !inlineButtonsEqual(
      sanitizeButtonsDraft(draft.buttonsDraft),
      defaultButtons
    ),
    totalButtonsCount: draft.buttonsDraft.reduce((acc, row) => acc + row.length, 0),
    totalErrors: (validation?.standard_errors.length ?? 0) + (validation?.rich_errors.length ?? 0),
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
