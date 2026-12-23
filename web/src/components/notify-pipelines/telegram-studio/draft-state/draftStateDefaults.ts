import type { TelegramPosterStyle } from '../../TelegramRichPreview';
import {
  TELEGRAM_EVENT_SCENARIOS,
  type TelegramTemplateEventKey,
} from '../../telegramTemplateHelpers';
import {
  buildInitialDraft,
  toDraftSnapshot,
  type StudioDraftSnapshot,
  type StudioViewMode,
} from '../studioDraftHelpers';
import type { TelegramStudioDraftState, UseTelegramStudioDraftStateParams } from './types';

export function resolvePosterStyle(posterStyle?: string): TelegramPosterStyle {
  return posterStyle === 'poster' ? 'poster' : 'backdrop';
}

export function resolveDefaultScenarioKey(event: TelegramTemplateEventKey): string {
  return TELEGRAM_EVENT_SCENARIOS[event][0]?.key ?? 'single';
}

export function resolveInitialViewMode(isCompactStudio: boolean): StudioViewMode {
  return isCompactStudio ? 'code' : 'split';
}

export function createInitialDraftState(
  params: UseTelegramStudioDraftStateParams,
  isCompactStudio: boolean
): TelegramStudioDraftState {
  const initialDraft = buildInitialDraft({
    event: params.event,
    eventLabel: params.eventLabel,
    editingTemplate: params.editingTemplate,
    startBlank: params.startBlank,
    defaultStd: params.defaultStd,
    defaultRich: params.defaultRich,
    defaultButtons: params.defaultButtons,
    telegramConfig: params.telegramConfig,
  });

  return {
    activeTab: params.initialTab,
    lastCodeTab: params.initialTab,
    viewMode: resolveInitialViewMode(isCompactStudio),
    scenarioKey: resolveDefaultScenarioKey(params.event),
    stdDraft: initialDraft.stdDraft,
    richDraft: initialDraft.richDraft,
    buttonsDraft: initialDraft.buttonsDraft,
    posterStyleDraft: initialDraft.posterStyleDraft,
    templateName: initialDraft.templateName,
    showSaveAsBar: initialDraft.showSaveAsBar,
    detachedNew: false,
    baselineSnapshot: toDraftSnapshot(initialDraft),
    showVarMenu: false,
    showSyntaxHelp: false,
  };
}

export function createReopenedDraftState(
  state: TelegramStudioDraftState,
  params: UseTelegramStudioDraftStateParams
): TelegramStudioDraftState {
  const seeded = buildInitialDraft({
    event: params.event,
    eventLabel: params.eventLabel,
    editingTemplate: params.editingTemplate,
    startBlank: params.startBlank,
    defaultStd: params.defaultStd,
    defaultRich: params.defaultRich,
    defaultButtons: params.defaultButtons,
    telegramConfig: params.telegramConfig,
  });

  return {
    ...state,
    activeTab: params.initialTab,
    lastCodeTab: params.initialTab,
    detachedNew: false,
    scenarioKey: resolveDefaultScenarioKey(params.event),
    stdDraft: seeded.stdDraft,
    richDraft: seeded.richDraft,
    buttonsDraft: seeded.buttonsDraft,
    posterStyleDraft: seeded.posterStyleDraft,
    templateName: seeded.templateName,
    showSaveAsBar: seeded.showSaveAsBar,
    baselineSnapshot: toDraftSnapshot(seeded),
    showVarMenu: false,
    showSyntaxHelp: false,
  };
}

export function getCurrentDraftSnapshot(
  state: Pick<
    TelegramStudioDraftState,
    'stdDraft' | 'richDraft' | 'buttonsDraft' | 'templateName' | 'detachedNew'
  >
): StudioDraftSnapshot {
  return toDraftSnapshot({
    stdDraft: state.stdDraft,
    richDraft: state.richDraft,
    buttonsDraft: state.buttonsDraft,
    templateName: state.templateName,
    detachedNew: state.detachedNew,
  });
}

export function isDraftStateDirty(
  open: boolean,
  currentSnapshot: StudioDraftSnapshot,
  baselineSnapshot: StudioDraftSnapshot
): boolean {
  return (
    open &&
    (Object.keys(currentSnapshot) as Array<keyof StudioDraftSnapshot>).some(
      (key) => currentSnapshot[key] !== baselineSnapshot[key]
    )
  );
}
