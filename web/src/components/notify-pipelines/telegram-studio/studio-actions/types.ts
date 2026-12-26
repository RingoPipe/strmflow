import type { TelegramTemplateValidationResult } from '../../../../api/integrations';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../../types/config';
import type { TelegramPosterStyle } from '../../TelegramRichPreview';
import type { TelegramTemplateEventKey } from '../../telegramTemplateHelpers';
import type { TelegramConfig } from '../../types';
import type { StudioTab, UseTelegramTemplateStudioParams } from '../studioDraftHelpers';

export interface UseTelegramStudioActionsParams {
  open?: boolean;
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
