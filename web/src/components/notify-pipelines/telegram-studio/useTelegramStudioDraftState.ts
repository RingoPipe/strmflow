import { useCallback, useEffect, useMemo, useState } from 'react';
import { useMediaQuery } from '../../../hooks/useMediaQuery';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types/config';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import {
  TELEGRAM_EVENT_SCENARIOS,
  type TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import type { TelegramConfig } from '../types';
import {
  appendButtonInRow,
  appendButtonRow,
  buildInitialDraft,
  deleteButtonAt,
  patchButtonField,
  toDraftSnapshot,
  type StudioDraftSnapshot,
  type StudioTab,
  type StudioViewMode,
} from './studioDraftHelpers';

export interface UseTelegramStudioDraftStateParams {
  open: boolean;
  event: TelegramTemplateEventKey;
  eventLabel: string;
  initialTab: 'standard' | 'rich';
  telegramConfig: TelegramConfig;
  editingTemplate?: TelegramSavedTemplate | null;
  startBlank: boolean;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
}

export function useTelegramStudioDraftState(params: UseTelegramStudioDraftStateParams) {
  const {
    open,
    event,
    eventLabel,
    initialTab,
    telegramConfig,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    onPosterStyleChange,
  } = params;
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];

  const initialDraft = useMemo(
    () =>
      buildInitialDraft({
        event,
        eventLabel,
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
      eventLabel,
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
    eventLabel,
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

  const currentSnapshot = toDraftSnapshot({
    stdDraft,
    richDraft,
    buttonsDraft,
    templateName,
    detachedNew,
  });
  const markClean = () => setBaselineSnapshot(currentSnapshot);

  const isDirty =
    open &&
    (Object.keys(currentSnapshot) as Array<keyof typeof currentSnapshot>).some(
      (k) => currentSnapshot[k] !== baselineSnapshot[k]
    );

  return {
    activeTab,
    setActiveTab,
    setLastCodeTab,
    previewCodeTab,
    viewMode,
    setViewMode,
    scenarioKey,
    setScenarioKey,
    stdDraft,
    setStdDraft,
    richDraft,
    setRichDraft,
    currentCode,
    setCurrentCode,
    buttonsDraft,
    setButtonsDraft,
    posterStyleDraft,
    templateName,
    setTemplateName,
    showSaveAsBar,
    setShowSaveAsBar,
    detachedNew,
    setDetachedNew,
    showVarMenu,
    setShowVarMenu,
    varMenuContainer,
    setVarMenuContainer,
    showSyntaxHelp,
    setShowSyntaxHelp,
    isDirty,
    markClean,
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
  };
}
