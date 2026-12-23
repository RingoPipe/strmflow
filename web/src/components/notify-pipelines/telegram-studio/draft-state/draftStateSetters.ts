import type { Dispatch, SetStateAction } from 'react';
import type { TelegramInlineButtonTemplate } from '../../../../types/config';
import type { TelegramTemplateEventKey } from '../../telegramTemplateHelpers';
import type { StudioTab, StudioViewMode } from '../studioDraftHelpers';
import type { TelegramStudioDraftAction } from './types';

export function createDraftStateSetters(dispatch: Dispatch<TelegramStudioDraftAction>) {
  return {
    setActiveTab: (value: SetStateAction<StudioTab>) =>
      dispatch({ type: 'set_field', field: 'activeTab', value }),
    setLastCodeTab: (value: SetStateAction<'standard' | 'rich'>) =>
      dispatch({ type: 'set_field', field: 'lastCodeTab', value }),
    setViewMode: (value: SetStateAction<StudioViewMode>) =>
      dispatch({ type: 'set_field', field: 'viewMode', value }),
    setScenarioKey: (value: SetStateAction<string>) =>
      dispatch({ type: 'set_field', field: 'scenarioKey', value }),
    setStdDraft: (value: SetStateAction<string>) =>
      dispatch({ type: 'set_field', field: 'stdDraft', value }),
    setRichDraft: (value: SetStateAction<string>) =>
      dispatch({ type: 'set_field', field: 'richDraft', value }),
    setButtonsDraft: (value: SetStateAction<TelegramInlineButtonTemplate[][]>) =>
      dispatch({ type: 'set_field', field: 'buttonsDraft', value }),
    setTemplateName: (value: SetStateAction<string>) =>
      dispatch({ type: 'set_field', field: 'templateName', value }),
    setShowSaveAsBar: (value: SetStateAction<boolean>) =>
      dispatch({ type: 'set_field', field: 'showSaveAsBar', value }),
    setDetachedNew: (value: SetStateAction<boolean>) =>
      dispatch({ type: 'set_field', field: 'detachedNew', value }),
    setShowVarMenu: (value: SetStateAction<boolean>) =>
      dispatch({ type: 'set_field', field: 'showVarMenu', value }),
    setShowSyntaxHelp: (value: SetStateAction<boolean>) =>
      dispatch({ type: 'set_field', field: 'showSyntaxHelp', value }),
    markClean: () => dispatch({ type: 'mark_clean' }),
    handleSelectTab: (tab: StudioTab) => dispatch({ type: 'select_tab', tab }),
    addButtonInRow: (rowIdx: number) => dispatch({ type: 'add_button_in_row', rowIdx }),
    updateButtonField: (
      rowIdx: number,
      btnIdx: number,
      patch: Partial<TelegramInlineButtonTemplate>
    ) => dispatch({ type: 'update_button_field', rowIdx, btnIdx, patch }),
    removeButton: (rowIdx: number, btnIdx: number) =>
      dispatch({ type: 'remove_button', rowIdx, btnIdx }),
    removeButtonRow: (rowIdx: number) => dispatch({ type: 'remove_button_row', rowIdx }),
    addButtonRowForEvent: (event: TelegramTemplateEventKey) =>
      dispatch({ type: 'add_button_row', event }),
  };
}
