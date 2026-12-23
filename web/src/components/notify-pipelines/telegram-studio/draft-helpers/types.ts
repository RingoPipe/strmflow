import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../../types/config';
import type { TelegramPosterStyle } from '../../TelegramRichPreview';
import type { TelegramTemplateEventKey } from '../../telegramTemplateHelpers';
import type { TelegramConfig } from '../../types';

export type StudioTab = 'standard' | 'rich' | 'buttons';
export type StudioViewMode = 'code' | 'split' | 'preview';

export interface UseTelegramTemplateStudioParams {
  open: boolean;
  event: TelegramTemplateEventKey;
  initialTab: 'standard' | 'rich';
  telegramConfig: TelegramConfig;
  editingTemplate?: TelegramSavedTemplate | null;
  startBlank?: boolean;
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
  onApply: (next: {
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => void;
  onSaveAsTemplate?: (next: {
    id?: string;
    name: string;
    event: TelegramTemplateEventKey;
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => void;
  onClose: () => void;
}

export interface StudioDraftSnapshot {
  stdDraft: string;
  richDraft: string;
  buttonsKey: string;
  templateName: string;
  detachedNew: boolean;
}
