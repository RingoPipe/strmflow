import type { SetStateAction } from 'react';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../../types/config';
import type { TelegramPosterStyle } from '../../TelegramRichPreview';
import type { TelegramTemplateEventKey } from '../../telegramTemplateHelpers';
import type { TelegramConfig } from '../../types';
import type { StudioDraftSnapshot, StudioTab, StudioViewMode } from '../studioDraftHelpers';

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

export interface TelegramStudioDraftState {
  activeTab: StudioTab;
  lastCodeTab: 'standard' | 'rich';
  viewMode: StudioViewMode;
  scenarioKey: string;
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  posterStyleDraft: TelegramPosterStyle;
  templateName: string;
  showSaveAsBar: boolean;
  detachedNew: boolean;
  baselineSnapshot: StudioDraftSnapshot;
  showVarMenu: boolean;
  showSyntaxHelp: boolean;
}

export type SettableDraftField =
  | 'activeTab'
  | 'lastCodeTab'
  | 'viewMode'
  | 'scenarioKey'
  | 'stdDraft'
  | 'richDraft'
  | 'buttonsDraft'
  | 'templateName'
  | 'showSaveAsBar'
  | 'detachedNew'
  | 'showVarMenu'
  | 'showSyntaxHelp';

export type SetDraftFieldAction<K extends SettableDraftField = SettableDraftField> = {
  [P in K]: {
    type: 'set_field';
    field: P;
    value: SetStateAction<TelegramStudioDraftState[P]>;
  };
}[K];

export type TelegramStudioDraftAction =
  | SetDraftFieldAction
  | { type: 'reset_for_open'; params: UseTelegramStudioDraftStateParams }
  | { type: 'select_tab'; tab: StudioTab }
  | { type: 'set_poster_style'; posterStyle: TelegramPosterStyle }
  | { type: 'mark_clean' }
  | { type: 'add_button_row'; event: TelegramTemplateEventKey }
  | { type: 'add_button_in_row'; rowIdx: number }
  | {
      type: 'update_button_field';
      rowIdx: number;
      btnIdx: number;
      patch: Partial<TelegramInlineButtonTemplate>;
    }
  | { type: 'remove_button'; rowIdx: number; btnIdx: number }
  | { type: 'remove_button_row'; rowIdx: number };
