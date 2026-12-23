import type { SetStateAction } from 'react';
import {
  appendButtonInRow,
  appendButtonRow,
  deleteButtonAt,
  patchButtonField,
} from '../studioDraftHelpers';
import { createReopenedDraftState, getCurrentDraftSnapshot } from './draftStateDefaults';
import type { TelegramStudioDraftAction, TelegramStudioDraftState } from './types';

export function resolveSetStateAction<T>(prev: T, next: SetStateAction<T>): T {
  return typeof next === 'function' ? (next as (current: T) => T)(prev) : next;
}

export function telegramStudioDraftReducer(
  state: TelegramStudioDraftState,
  action: TelegramStudioDraftAction
): TelegramStudioDraftState {
  switch (action.type) {
    case 'set_field': {
      const nextValue = resolveSetStateAction(state[action.field], action.value as never);
      if (Object.is(state[action.field], nextValue)) {
        return state;
      }
      return {
        ...state,
        [action.field]: nextValue,
      };
    }
    case 'reset_for_open':
      return createReopenedDraftState(state, action.params);
    case 'select_tab':
      return {
        ...state,
        activeTab: action.tab,
        lastCodeTab:
          action.tab === 'standard' || action.tab === 'rich' ? action.tab : state.lastCodeTab,
      };
    case 'set_poster_style':
      if (state.posterStyleDraft === action.posterStyle) {
        return state;
      }
      return {
        ...state,
        posterStyleDraft: action.posterStyle,
      };
    case 'mark_clean':
      return {
        ...state,
        baselineSnapshot: getCurrentDraftSnapshot(state),
      };
    case 'add_button_row':
      return {
        ...state,
        buttonsDraft: appendButtonRow(state.buttonsDraft, action.event),
      };
    case 'add_button_in_row':
      return {
        ...state,
        buttonsDraft: appendButtonInRow(state.buttonsDraft, action.rowIdx),
      };
    case 'update_button_field':
      return {
        ...state,
        buttonsDraft: patchButtonField(
          state.buttonsDraft,
          action.rowIdx,
          action.btnIdx,
          action.patch
        ),
      };
    case 'remove_button':
      return {
        ...state,
        buttonsDraft: deleteButtonAt(state.buttonsDraft, action.rowIdx, action.btnIdx),
      };
    case 'remove_button_row':
      return {
        ...state,
        buttonsDraft: state.buttonsDraft.filter((_, index) => index !== action.rowIdx),
      };
  }
}
