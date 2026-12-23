import { useCallback, useEffect, useMemo, useReducer, useState } from 'react';
import { useMediaQuery } from '../../../hooks/useMediaQuery';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import {
  createInitialDraftState,
  getCurrentDraftSnapshot,
  isDraftStateDirty,
  resolvePosterStyle,
} from './draft-state/draftStateDefaults';
import { telegramStudioDraftReducer } from './draft-state/draftStateReducer';
import { createDraftStateSetters } from './draft-state/draftStateSetters';
import type { UseTelegramStudioDraftStateParams } from './draft-state/types';

export type { UseTelegramStudioDraftStateParams } from './draft-state/types';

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

  const isCompactStudio = useMediaQuery('(max-width: 1023px)');
  const [state, dispatch] = useReducer(telegramStudioDraftReducer, undefined, () =>
    createInitialDraftState(params, isCompactStudio)
  );
  const [varMenuContainer, setVarMenuContainer] = useState<HTMLDivElement | null>(null);
  const { addButtonRowForEvent, setters } = useMemo(() => {
    const { addButtonRowForEvent: addRow, ...rest } = createDraftStateSetters(dispatch);
    return { addButtonRowForEvent: addRow, setters: rest };
  }, []);

  useEffect(() => {
    dispatch({
      type: 'set_poster_style',
      posterStyle: resolvePosterStyle(telegramConfig.emby_poster_style),
    });
  }, [telegramConfig.emby_poster_style]);

  useEffect(() => {
    if (open && isCompactStudio && state.viewMode === 'split') {
      setters.setViewMode('code');
    }
  }, [isCompactStudio, open, setters, state.viewMode]);

  useEffect(() => {
    if (!open) return;
    dispatch({
      type: 'reset_for_open',
      params: {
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
      },
    });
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

  const previewCodeTab: 'standard' | 'rich' =
    state.activeTab === 'buttons' ? state.lastCodeTab : state.activeTab;
  const currentCode = previewCodeTab === 'rich' ? state.richDraft : state.stdDraft;
  const setCurrentCode = useCallback(
    (next: string) =>
      previewCodeTab === 'rich' ? setters.setRichDraft(next) : setters.setStdDraft(next),
    [previewCodeTab, setters]
  );

  const handlePosterStyleSwitch = useCallback(
    (next: TelegramPosterStyle) => {
      dispatch({ type: 'set_poster_style', posterStyle: next });
      onPosterStyleChange?.(next);
    },
    [onPosterStyleChange]
  );

  const addButtonRow = useCallback(
    () => addButtonRowForEvent(event),
    [addButtonRowForEvent, event]
  );

  const isDirty = isDraftStateDirty(open, getCurrentDraftSnapshot(state), state.baselineSnapshot);

  return {
    activeTab: state.activeTab,
    previewCodeTab,
    viewMode: state.viewMode,
    scenarioKey: state.scenarioKey,
    stdDraft: state.stdDraft,
    richDraft: state.richDraft,
    currentCode,
    setCurrentCode,
    buttonsDraft: state.buttonsDraft,
    posterStyleDraft: state.posterStyleDraft,
    templateName: state.templateName,
    showSaveAsBar: state.showSaveAsBar,
    detachedNew: state.detachedNew,
    showVarMenu: state.showVarMenu,
    varMenuContainer,
    setVarMenuContainer,
    showSyntaxHelp: state.showSyntaxHelp,
    isDirty,
    handlePosterStyleSwitch,
    addButtonRow,
    ...setters,
  };
}
