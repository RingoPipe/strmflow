import { notify } from '../../../../stores/toastStore';
import type { TelegramInlineButtonTemplate } from '../../../../types/config';
import {
  cloneInlineButtonRows,
  getBlankTemplate,
  inlineButtonsEqual,
} from '../../telegramTemplateHelpers';
import { hasUnsafeTelegramButtonUrl } from '../draft-helpers/buttonHelpers';
import { sanitizeButtonsDraft } from '../studioDraftHelpers';
import type { UseTelegramStudioActionsParams } from './types';

type ResetCurrentParams = Pick<
  UseTelegramStudioActionsParams,
  | 'activeTab'
  | 'defaultStd'
  | 'defaultRich'
  | 'defaultButtons'
  | 'setStdDraft'
  | 'setRichDraft'
  | 'setButtonsDraft'
>;

type StartBlankParams = Pick<
  UseTelegramStudioActionsParams,
  | 'event'
  | 'eventLabel'
  | 'defaultButtons'
  | 'setDetachedNew'
  | 'setStdDraft'
  | 'setRichDraft'
  | 'setButtonsDraft'
  | 'setTemplateName'
  | 'setShowSaveAsBar'
>;

type ValidationParams = Pick<
  UseTelegramStudioActionsParams,
  'validation' | 'buttonsDraft' | 'activeTab' | 'handleSelectTab'
>;

type SaveDraftParams = Pick<
  UseTelegramStudioActionsParams,
  | 'event'
  | 'eventLabel'
  | 'editingTemplate'
  | 'activeTab'
  | 'stdDraft'
  | 'richDraft'
  | 'buttonsDraft'
  | 'templateName'
  | 'detachedNew'
  | 'defaultStd'
  | 'defaultRich'
  | 'defaultButtons'
  | 'validation'
  | 'handleSelectTab'
  | 'markClean'
  | 'onApply'
  | 'onSaveAsTemplate'
  | 'onClose'
>;

export function resetCurrentDraft(params: ResetCurrentParams): void {
  const {
    activeTab,
    defaultStd,
    defaultRich,
    defaultButtons,
    setStdDraft,
    setRichDraft,
    setButtonsDraft,
  } = params;

  if (activeTab === 'buttons') {
    setButtonsDraft(cloneInlineButtonRows(defaultButtons));
    notify('info', '已恢复底部按钮默认配置');
    return;
  }
  if (activeTab === 'rich') setRichDraft(defaultRich);
  else setStdDraft(defaultStd);
  notify('info', `已恢复「${activeTab === 'rich' ? 'Rich Message' : '普通模板'}」预设默认`);
}

export function startBlankTemplate(params: StartBlankParams): void {
  const {
    event,
    eventLabel,
    defaultButtons,
    setDetachedNew,
    setStdDraft,
    setRichDraft,
    setButtonsDraft,
    setTemplateName,
    setShowSaveAsBar,
  } = params;

  setDetachedNew(true);
  setStdDraft(getBlankTemplate(event, 'standard'));
  setRichDraft(getBlankTemplate(event, 'rich'));
  setButtonsDraft(cloneInlineButtonRows(defaultButtons));
  setTemplateName(`${eventLabel} · 自定义模板`);
  setShowSaveAsBar(true);
  notify('info', '已切换为空白模板骨架，可自由编写并另存为我的模板');
}

function rejectInvalidDraft(params: ValidationParams, switchTab: boolean): boolean {
  const { validation, buttonsDraft, activeTab, handleSelectTab } = params;
  if (validation && !validation.valid) {
    const total = validation.standard_errors.length + validation.rich_errors.length;
    notify('error', `当前模板存在 ${total} 处语法错误，请修正后再保存`);
    if (switchTab) {
      if (validation.rich_errors.length > 0 && activeTab !== 'rich') handleSelectTab('rich');
      else if (validation.standard_errors.length > 0 && activeTab !== 'standard') {
        handleSelectTab('standard');
      }
    }
    return true;
  }
  if (hasUnsafeTelegramButtonUrl(buttonsDraft)) {
    notify('error', '底部按钮存在不合法的链接协议，请修正后再保存');
    if (switchTab && activeTab !== 'buttons') {
      handleSelectTab('buttons');
    }
    return true;
  }
  return false;
}

function getCustomButtonsValue(
  buttonsDraft: TelegramInlineButtonTemplate[][],
  defaultButtons: TelegramInlineButtonTemplate[][]
): TelegramInlineButtonTemplate[][] | null {
  const cleaned = sanitizeButtonsDraft(buttonsDraft);
  return inlineButtonsEqual(cleaned, defaultButtons) ? null : cleaned;
}

export function saveNamedTemplate(params: SaveDraftParams): void {
  const {
    event,
    eventLabel,
    editingTemplate,
    detachedNew,
    stdDraft,
    richDraft,
    buttonsDraft,
    templateName,
    defaultButtons,
    markClean,
    onSaveAsTemplate,
    onClose,
  } = params;

  if (!onSaveAsTemplate || rejectInvalidDraft(params, false)) return;
  const effectiveEditingTemplate = detachedNew ? null : editingTemplate;
  onSaveAsTemplate({
    id: effectiveEditingTemplate?.id,
    name: templateName.trim() || `${eventLabel} · 自定义模板`,
    event,
    standardTemplate: stdDraft,
    richHtml: richDraft,
    inlineButtons: getCustomButtonsValue(buttonsDraft, defaultButtons),
  });
  markClean();
  onClose();
}

export function saveOrApplyDraft(params: SaveDraftParams): void {
  const {
    event,
    editingTemplate,
    detachedNew,
    stdDraft,
    richDraft,
    buttonsDraft,
    templateName,
    defaultStd,
    defaultRich,
    defaultButtons,
    markClean,
    onApply,
    onSaveAsTemplate,
    onClose,
  } = params;

  if (rejectInvalidDraft(params, true)) return;
  const effectiveEditingTemplate = detachedNew ? null : editingTemplate;
  const customButtonsValue = getCustomButtonsValue(buttonsDraft, defaultButtons);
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
}
