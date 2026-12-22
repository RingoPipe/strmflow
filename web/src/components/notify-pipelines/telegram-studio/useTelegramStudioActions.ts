import { useState } from 'react';
import { integrationsApi, type TelegramTemplateValidationResult } from '../../../api/integrations';
import { notify } from '../../../stores/toastStore';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types/config';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import {
  cloneInlineButtonRows,
  getBlankTemplate,
  inlineButtonsEqual,
  type TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import type { TelegramConfig } from '../types';
import {
  buildTestTelegramConfig,
  sanitizeButtonsDraft,
  type StudioTab,
  type UseTelegramTemplateStudioParams,
} from './studioDraftHelpers';

export interface UseTelegramStudioActionsParams {
  event: TelegramTemplateEventKey;
  eventLabel: string;
  telegramConfig: TelegramConfig;
  editingTemplate?: TelegramSavedTemplate | null;
  activeTab: StudioTab;
  previewCodeTab: 'standard' | 'rich';
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  posterStyleDraft: TelegramPosterStyle;
  templateName: string;
  detachedNew: boolean;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
  validation: TelegramTemplateValidationResult | null;
  setActiveTab: (tab: StudioTab) => void;
  setLastCodeTab: (tab: 'standard' | 'rich') => void;
  setStdDraft: (next: string) => void;
  setRichDraft: (next: string) => void;
  setButtonsDraft: (next: TelegramInlineButtonTemplate[][]) => void;
  setTemplateName: (next: string) => void;
  setShowSaveAsBar: (next: boolean) => void;
  setDetachedNew: (next: boolean) => void;
  handleSelectTab: (tab: StudioTab) => void;
  markClean: () => void;
  onApply: UseTelegramTemplateStudioParams['onApply'];
  onSaveAsTemplate?: UseTelegramTemplateStudioParams['onSaveAsTemplate'];
  onClose: () => void;
}

export function useTelegramStudioActions(params: UseTelegramStudioActionsParams) {
  const {
    event,
    eventLabel,
    telegramConfig,
    editingTemplate,
    activeTab,
    previewCodeTab,
    stdDraft,
    richDraft,
    buttonsDraft,
    posterStyleDraft,
    templateName,
    detachedNew,
    defaultStd,
    defaultRich,
    defaultButtons,
    validation,
    setActiveTab,
    setLastCodeTab,
    setStdDraft,
    setRichDraft,
    setButtonsDraft,
    setTemplateName,
    setShowSaveAsBar,
    setDetachedNew,
    handleSelectTab,
    markClean,
    onApply,
    onSaveAsTemplate,
    onClose,
  } = params;

  const [transpiling, setTranspiling] = useState(false);
  const [testingScenario, setTestingScenario] = useState('');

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
    setTemplateName(`${eventLabel} · 自定义模板`);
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
      name: templateName.trim() || `${eventLabel} · 自定义模板`,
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
