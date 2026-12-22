import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { integrationsApi, type TelegramTemplateDiagnostic } from '../../../api/integrations';
import { useMediaQuery } from '../../../hooks/useMediaQuery';
import { notify } from '../../../stores/toastStore';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_TEMPLATE_EVENTS,
  cloneInlineButtonRows,
  getBlankTemplate,
  getDefaultInlineButtons,
  getPresetTemplate,
  inlineButtonsEqual,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
} from '../telegramTemplateHelpers';
import {
  appendButtonInRow,
  appendButtonRow,
  buildInitialDraft,
  buildTestTelegramConfig,
  computeCursorEdit,
  computeIndentedSelection,
  computeLineRange,
  deleteButtonAt,
  groupTemplateVariables,
  patchButtonField,
  sanitizeButtonsDraft,
  toDraftSnapshot,
  type StudioDraftSnapshot,
  type StudioTab,
  type StudioViewMode,
  type UseTelegramTemplateStudioParams,
} from './studioDraftHelpers';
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

  const initialDraft = useMemo(
    () =>
      buildInitialDraft({
        event,
        eventLabel: eventMeta.label,
        editingTemplate,
        startBlank,
        defaultStd,
        defaultRich,
        defaultButtons,
        telegramConfig,
      }),
    // Only used to seed initial state on mount; open effect handles re-opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    []
  );

  const isCompactStudio = useMediaQuery('(max-width: 1023px)');
  const [activeTab, setActiveTab] = useState<StudioTab>(initialTab);
  const [lastCodeTab, setLastCodeTab] = useState<'standard' | 'rich'>(initialTab);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    isCompactStudio ? 'code' : 'split'
  );
  const [scenarioKey, setScenarioKey] = useState(scenarios[0]?.key ?? 'single');
  const [stdDraft, setStdDraft] = useState(initialDraft.stdDraft);
  const [richDraft, setRichDraft] = useState(initialDraft.richDraft);
  const [buttonsDraft, setButtonsDraft] = useState(initialDraft.buttonsDraft);
  const [posterStyleDraft, setPosterStyleDraft] = useState(initialDraft.posterStyleDraft);
  const [templateName, setTemplateName] = useState(initialDraft.templateName);
  const [showSaveAsBar, setShowSaveAsBar] = useState(initialDraft.showSaveAsBar);
  const [detachedNew, setDetachedNew] = useState(false);
  const [baselineSnapshot, setBaselineSnapshot] = useState<StudioDraftSnapshot>(() =>
    toDraftSnapshot(initialDraft)
  );
  const [showVarMenu, setShowVarMenu] = useState(false);
  const [varMenuContainer, setVarMenuContainer] = useState<HTMLDivElement | null>(null);
  const [showSyntaxHelp, setShowSyntaxHelp] = useState(false);
  const [transpiling, setTranspiling] = useState(false);
  const [testingScenario, setTestingScenario] = useState('');
  const { validating, validationError, validation } = useTelegramTemplateValidation({
    open,
    event,
    preset,
    stdDraft,
    richDraft,
  });

  const editorRef = useRef<HTMLTextAreaElement | null>(null);
  const restoreEditorFocusRef = useRef(false);

  useEffect(() => {
    setPosterStyleDraft(telegramConfig.emby_poster_style === 'poster' ? 'poster' : 'backdrop');
  }, [telegramConfig.emby_poster_style]);

  useEffect(() => {
    if (open && isCompactStudio && viewMode === 'split') setViewMode('code');
  }, [isCompactStudio, open, viewMode]);

  useEffect(() => {
    if (!open) return;
    const seeded = buildInitialDraft({
      event,
      eventLabel: eventMeta.label,
      editingTemplate,
      startBlank,
      defaultStd,
      defaultRich,
      defaultButtons,
      telegramConfig,
    });
    setActiveTab(initialTab);
    setLastCodeTab(initialTab);
    setDetachedNew(false);
    setScenarioKey(TELEGRAM_EVENT_SCENARIOS[event][0]?.key ?? 'single');
    setStdDraft(seeded.stdDraft);
    setRichDraft(seeded.richDraft);
    setButtonsDraft(seeded.buttonsDraft);
    setPosterStyleDraft(seeded.posterStyleDraft);
    setTemplateName(seeded.templateName);
    setShowSaveAsBar(seeded.showSaveAsBar);
    setBaselineSnapshot(toDraftSnapshot(seeded));
    setShowVarMenu(false);
    setShowSyntaxHelp(false);
    // Intentionally excludes telegramConfig.emby_poster_style so poster toggles do not reset drafts.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    open,
    event,
    eventMeta.label,
    initialTab,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    telegramConfig.custom_templates,
    telegramConfig.custom_rich_templates,
    telegramConfig.custom_inline_buttons,
  ]);

  const previewCodeTab: 'standard' | 'rich' = activeTab === 'buttons' ? lastCodeTab : activeTab;
  const currentCode = previewCodeTab === 'rich' ? richDraft : stdDraft;
  const setCurrentCode = useCallback(
    (next: string) => (previewCodeTab === 'rich' ? setRichDraft(next) : setStdDraft(next)),
    [previewCodeTab]
  );

  const handleSelectTab = (tab: StudioTab) => {
    setActiveTab(tab);
    if (tab === 'standard' || tab === 'rich') setLastCodeTab(tab);
  };

  const handlePosterStyleSwitch = (next: TelegramPosterStyle) => {
    setPosterStyleDraft(next);
    onPosterStyleChange?.(next);
  };

  const groupedVariables = useMemo(() => groupTemplateVariables(variables), [variables]);
  const activeScenario = useMemo(
    () => scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0],
    [scenarios, scenarioKey]
  );

  const livePreviewHtml = useMemo(() => {
    const remote = validation?.previews?.find((p) => p.scenario === activeScenario.key);
    if (remote) return previewCodeTab === 'rich' ? remote.rich_html : remote.standard_html;
    return renderTelegramTemplatePreview(currentCode, event, activeScenario.key);
  }, [validation, activeScenario, previewCodeTab, currentCode, event]);

  const activeErrors = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation ? [] : activeTab === 'rich' ? validation.rich_errors : validation.standard_errors,
    [validation, activeTab]
  );
  const activeWarnings = useMemo<TelegramTemplateDiagnostic[]>(
    () =>
      !validation ? [] : validation.warnings.filter((w) => !w.target || w.target === activeTab),
    [validation, activeTab]
  );

  const applyEditAtCursor = (action: { wrap?: [string, string]; insert?: string }) => {
    const el = editorRef.current;
    const { next, cursorStart, cursorEnd } = computeCursorEdit(currentCode, el, action);
    setCurrentCode(next);
    if (el && cursorStart !== undefined && cursorEnd !== undefined) {
      window.requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(cursorStart, cursorEnd);
      });
    }
  };

  const indentSelection = (direction: 'indent' | 'outdent') => {
    const el = editorRef.current;
    if (!el || typeof el.selectionStart !== 'number' || typeof el.selectionEnd !== 'number') return;
    const res = computeIndentedSelection(
      currentCode,
      el.selectionStart,
      el.selectionEnd,
      direction
    );
    if (!res) return;
    setCurrentCode(res.next);
    window.requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(res.nextStart, res.nextEnd);
    });
  };

  const jumpToLine = (line: number) => {
    const el = editorRef.current;
    if (!el) return;
    const [start, end] = computeLineRange(currentCode, line);
    el.focus();
    el.setSelectionRange(start, end);
  };

  const handleTranspile = async () => {
    setTranspiling(true);
    try {
      const res = await integrationsApi.transpileTelegramTemplate({
        event,
        standard_template: stdDraft,
      });
      setRichDraft(res.rich_html);
      setActiveTab('rich');
      setLastCodeTab('rich');
      notify('success', '已按普通模板重新转译为 Rich Message HTML');
    } catch (e) {
      notify('error', e instanceof Error ? e.message : '转译失败');
    } finally {
      setTranspiling(false);
    }
  };

  const handleSendTest = async (scenario: string) => {
    setTestingScenario(scenario);
    try {
      const res = await integrationsApi.testTelegramTemplate({
        event,
        scenario,
        mode: previewCodeTab === 'rich' ? 'rich' : 'standard',
        telegram: buildTestTelegramConfig({
          event,
          telegramConfig,
          stdDraft,
          richDraft,
          buttonsDraft,
          posterStyleDraft,
          defaultStd,
          defaultRich,
          defaultButtons,
        }),
      });
      notify('success', res.message);
    } catch (e) {
      notify('error', e instanceof Error ? e.message : '发送测试消息失败');
    } finally {
      setTestingScenario('');
    }
  };

  const currentSnapshot = toDraftSnapshot({
    stdDraft,
    richDraft,
    buttonsDraft,
    templateName,
    detachedNew,
  });
  const markClean = () => setBaselineSnapshot(currentSnapshot);

  const handleResetCurrent = () => {
    if (activeTab === 'buttons') {
      setButtonsDraft(cloneInlineButtonRows(defaultButtons));
      notify('info', '已恢复底部按钮默认配置');
      return;
    }
    if (activeTab === 'rich') setRichDraft(defaultRich);
    else setStdDraft(defaultStd);
    notify('info', `已恢复「${activeTab === 'rich' ? 'Rich Message' : '普通模板'}」预设默认`);
  };

  const effectiveEditingTemplate = detachedNew ? null : editingTemplate;

  const handleStartBlank = () => {
    setDetachedNew(true);
    setStdDraft(getBlankTemplate(event, 'standard'));
    setRichDraft(getBlankTemplate(event, 'rich'));
    setButtonsDraft(cloneInlineButtonRows(defaultButtons));
    setTemplateName(`${eventMeta.label} · 自定义模板`);
    setShowSaveAsBar(true);
    notify('info', '已切换为空白模板骨架，可自由编写并另存为我的模板');
  };

  const rejectInvalidDraft = (switchTab: boolean): boolean => {
    if (!validation || validation.valid) return false;
    const total = validation.standard_errors.length + validation.rich_errors.length;
    notify('error', `当前模板存在 ${total} 处语法错误，请修正后再保存`);
    if (switchTab) {
      if (validation.rich_errors.length > 0 && activeTab !== 'rich') handleSelectTab('rich');
      else if (validation.standard_errors.length > 0 && activeTab !== 'standard') {
        handleSelectTab('standard');
      }
    }
    return true;
  };

  const getCustomButtonsValue = () => {
    const cleaned = sanitizeButtonsDraft(buttonsDraft);
    return inlineButtonsEqual(cleaned, defaultButtons) ? null : cleaned;
  };

  const handleSaveNamedTemplate = () => {
    if (!onSaveAsTemplate || rejectInvalidDraft(false)) return;
    onSaveAsTemplate({
      id: effectiveEditingTemplate?.id,
      name: templateName.trim() || `${eventMeta.label} · 自定义模板`,
      event,
      standardTemplate: stdDraft,
      richHtml: richDraft,
      inlineButtons: getCustomButtonsValue(),
    });
    markClean();
    onClose();
  };

  const handleSave = () => {
    if (rejectInvalidDraft(true)) return;
    const customButtonsValue = getCustomButtonsValue();
    if (effectiveEditingTemplate && onSaveAsTemplate) {
      onSaveAsTemplate({
        id: effectiveEditingTemplate.id,
        name: templateName.trim() || effectiveEditingTemplate.name,
        event,
        standardTemplate: stdDraft,
        richHtml: richDraft,
        inlineButtons: customButtonsValue,
      });
    } else {
      onApply({
        standardTemplate: stdDraft.trim() === defaultStd.trim() ? '' : stdDraft,
        richHtml: richDraft.trim() === defaultRich.trim() ? '' : richDraft,
        inlineButtons: customButtonsValue,
      });
    }
    markClean();
    onClose();
  };

  const isDirty =
    open &&
    (Object.keys(currentSnapshot) as Array<keyof typeof currentSnapshot>).some(
      (k) => currentSnapshot[k] !== baselineSnapshot[k]
    );

  return {
    eventMeta,
    scenarios,
    activeTab,
    previewCodeTab,
    viewMode,
    setViewMode,
    setScenarioKey,
    currentCode,
    setCurrentCode,
    buttonsDraft,
    posterStyleDraft,
    templateName,
    setTemplateName,
    showSaveAsBar,
    setShowSaveAsBar,
    showVarMenu,
    setShowVarMenu,
    varMenuContainer,
    setVarMenuContainer,
    showSyntaxHelp,
    setShowSyntaxHelp,
    transpiling,
    testingScenario,
    validating,
    validationError,
    activeErrors,
    activeWarnings,
    groupedVariables,
    activeScenario,
    livePreviewHtml,
    previewButtons: open
      ? resolveInlineButtonsPreview(buttonsDraft, event, activeScenario.key)
      : [],
    stdCustomized: stdDraft.trim() !== defaultStd.trim(),
    richCustomized: richDraft.trim() !== defaultRich.trim(),
    buttonsCustomized: !inlineButtonsEqual(sanitizeButtonsDraft(buttonsDraft), defaultButtons),
    totalButtonsCount: buttonsDraft.reduce((acc, row) => acc + row.length, 0),
    totalErrors: (validation?.standard_errors.length ?? 0) + (validation?.rich_errors.length ?? 0),
    isDirty,
    editorRef,
    restoreEditorFocusRef,
    handleSelectTab,
    handlePosterStyleSwitch,
    addButtonRow: () => setButtonsDraft((prev) => appendButtonRow(prev, event)),
    addButtonInRow: (rowIdx: number) => setButtonsDraft((prev) => appendButtonInRow(prev, rowIdx)),
    updateButtonField: (
      rowIdx: number,
      btnIdx: number,
      patch: Partial<TelegramInlineButtonTemplate>
    ) => setButtonsDraft((prev) => patchButtonField(prev, rowIdx, btnIdx, patch)),
    removeButton: (rowIdx: number, btnIdx: number) =>
      setButtonsDraft((prev) => deleteButtonAt(prev, rowIdx, btnIdx)),
    removeButtonRow: (rowIdx: number) =>
      setButtonsDraft((prev) => prev.filter((_, r) => r !== rowIdx)),
    applyEditAtCursor,
    indentSelection,
    jumpToLine,
    handleTranspile,
    handleSendTest,
    handleResetCurrent,
    handleStartBlank,
    handleSaveNamedTemplate,
    handleSave,
  };
}
