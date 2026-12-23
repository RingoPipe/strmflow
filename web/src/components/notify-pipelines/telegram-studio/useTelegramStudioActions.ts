import {
  resetCurrentDraft,
  saveNamedTemplate,
  saveOrApplyDraft,
  startBlankTemplate,
} from './studio-actions/studioDraftSaveActions';
import type { UseTelegramStudioActionsParams } from './studio-actions/types';
import { useTelegramStudioRemoteActions } from './studio-actions/useTelegramStudioRemoteActions';

export type { UseTelegramStudioActionsParams } from './studio-actions/types';

export function useTelegramStudioActions(params: UseTelegramStudioActionsParams) {
  const { transpiling, testingScenario, handleTranspile, handleSendTest } =
    useTelegramStudioRemoteActions(params);

  const handleResetCurrent = () => resetCurrentDraft(params);
  const handleStartBlank = () => startBlankTemplate(params);
  const handleSaveNamedTemplate = () => saveNamedTemplate(params);
  const handleSave = () => saveOrApplyDraft(params);

  return {
    transpiling,
    testingScenario,
    handleTranspile,
    handleSendTest,
    handleResetCurrent,
    handleStartBlank,
    handleSaveNamedTemplate,
    handleSave,
  };
}
