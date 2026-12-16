import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import {
  cloneInlineButtonRows,
  getBlankTemplate,
  inlineButtonsEqual,
  type TelegramTemplateEventKey,
} from '../telegramTemplateHelpers';
import type { NotifyToastFn, TelegramConfig } from '../types';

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
  notify?: NotifyToastFn;
}

export interface StudioDraftSnapshot {
  stdDraft: string;
  richDraft: string;
  buttonsKey: string;
  posterStyleDraft: TelegramPosterStyle;
  templateName: string;
  detachedNew: boolean;
}

export function sanitizeButtonsDraft(
  rows: TelegramInlineButtonTemplate[][]
): TelegramInlineButtonTemplate[][] {
  return rows
    .map((row) =>
      row
        .map((btn) => ({
          text: btn.text.trim(),
          url: btn.url.trim(),
          style: (btn.style ?? '').trim(),
        }))
        .filter((btn) => btn.text.length > 0 && btn.url.length > 0)
    )
    .filter((row) => row.length > 0);
}

export function serializeButtons(rows: TelegramInlineButtonTemplate[][]): string {
  return JSON.stringify(rows);
}

export function buildInitialDraft(params: {
  event: TelegramTemplateEventKey;
  eventLabel: string;
  editingTemplate?: TelegramSavedTemplate | null;
  startBlank: boolean;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
  telegramConfig: TelegramConfig;
}) {
  const {
    event,
    eventLabel,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    telegramConfig,
  } = params;
  const posterStyleDraft: TelegramPosterStyle =
    telegramConfig.emby_poster_style === 'poster' ? 'poster' : 'backdrop';

  if (editingTemplate) {
    return {
      stdDraft: editingTemplate.standard_template || defaultStd,
      richDraft: editingTemplate.rich_html || defaultRich,
      buttonsDraft: cloneInlineButtonRows(editingTemplate.inline_buttons ?? defaultButtons),
      posterStyleDraft,
      templateName: editingTemplate.name,
      showSaveAsBar: true,
      detachedNew: false,
    };
  }
  if (startBlank) {
    return {
      stdDraft: getBlankTemplate(event, 'standard'),
      richDraft: getBlankTemplate(event, 'rich'),
      buttonsDraft: cloneInlineButtonRows(defaultButtons),
      posterStyleDraft,
      templateName: `${eventLabel} · 自定义模板`,
      showSaveAsBar: true,
      detachedNew: false,
    };
  }
  return {
    stdDraft: (telegramConfig.custom_templates?.[event] ?? '').trim() || defaultStd,
    richDraft: (telegramConfig.custom_rich_templates?.[event] ?? '').trim() || defaultRich,
    buttonsDraft: cloneInlineButtonRows(
      telegramConfig.custom_inline_buttons?.[event] ?? defaultButtons
    ),
    posterStyleDraft,
    templateName: '',
    showSaveAsBar: false,
    detachedNew: false,
  };
}

export function toDraftSnapshot(draft: {
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  posterStyleDraft: TelegramPosterStyle;
  templateName: string;
  detachedNew: boolean;
}): StudioDraftSnapshot {
  return {
    stdDraft: draft.stdDraft,
    richDraft: draft.richDraft,
    buttonsKey: serializeButtons(draft.buttonsDraft),
    posterStyleDraft: draft.posterStyleDraft,
    templateName: draft.templateName,
    detachedNew: draft.detachedNew,
  };
}

export function buildTestTelegramConfig(params: {
  event: TelegramTemplateEventKey;
  telegramConfig: TelegramConfig;
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  posterStyleDraft: TelegramPosterStyle;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
}): TelegramConfig {
  const {
    event,
    telegramConfig,
    stdDraft,
    richDraft,
    buttonsDraft,
    posterStyleDraft,
    defaultStd,
    defaultRich,
    defaultButtons,
  } = params;
  const nextCustomStd = { ...(telegramConfig.custom_templates ?? {}) };
  if (stdDraft.trim() === defaultStd.trim()) {
    delete nextCustomStd[event];
  } else {
    nextCustomStd[event] = stdDraft;
  }
  const nextCustomRich = { ...(telegramConfig.custom_rich_templates ?? {}) };
  if (richDraft.trim() === defaultRich.trim()) {
    delete nextCustomRich[event];
  } else {
    nextCustomRich[event] = richDraft;
  }
  const cleanedButtons = sanitizeButtonsDraft(buttonsDraft);
  const nextCustomButtons = { ...(telegramConfig.custom_inline_buttons ?? {}) };
  if (inlineButtonsEqual(cleanedButtons, defaultButtons)) {
    delete nextCustomButtons[event];
  } else {
    nextCustomButtons[event] = cleanedButtons;
  }
  return {
    ...telegramConfig,
    emby_poster_style: posterStyleDraft,
    custom_templates: nextCustomStd,
    custom_rich_templates: nextCustomRich,
    custom_inline_buttons: nextCustomButtons,
  };
}

export function computeCursorEdit(
  text: string,
  el: HTMLTextAreaElement | null,
  action: { wrap?: [string, string]; insert?: string }
): { next: string; cursorStart?: number; cursorEnd?: number } {
  if (el && typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number') {
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const selected = text.slice(start, end);
    let replacement = '';
    let cursorStart = start;
    let cursorEnd = start;
    if (action.wrap) {
      const [prefix, suffix] = action.wrap;
      const inner = selected || '内容';
      replacement = `${prefix}${inner}${suffix}`;
      cursorStart = start + prefix.length;
      cursorEnd = cursorStart + inner.length;
    } else if (action.insert) {
      replacement = action.insert;
      cursorStart = start + replacement.length;
      cursorEnd = cursorStart;
    }
    return {
      next: `${text.slice(0, start)}${replacement}${text.slice(end)}`,
      cursorStart,
      cursorEnd,
    };
  }
  if (action.wrap) {
    return { next: `${text}${action.wrap[0]}内容${action.wrap[1]}` };
  }
  return { next: action.insert ? `${text}${action.insert}` : text };
}

export function computeIndentedSelection(
  text: string,
  start: number,
  end: number,
  direction: 'indent' | 'outdent'
): { next: string; nextStart: number; nextEnd: number } | null {
  const lineStart = start === 0 ? 0 : text.lastIndexOf('\n', start - 1) + 1;
  const effectiveEnd = end > start && text[end - 1] === '\n' ? end - 1 : end;
  const lineEndIdx = text.indexOf('\n', effectiveEnd);
  const lineEnd = lineEndIdx === -1 ? text.length : lineEndIdx;
  const lines = text.slice(lineStart, lineEnd).split('\n');

  let firstLineDelta = 0;
  let totalDelta = 0;
  const updatedLines = lines.map((line, idx) => {
    if (direction === 'indent') {
      if (idx === 0) firstLineDelta = 2;
      totalDelta += 2;
      return `  ${line}`;
    }
    const match = /^(?: {1,2}|\t)/.exec(line);
    const removed = match ? match[0].length : 0;
    if (idx === 0) firstLineDelta = -removed;
    totalDelta -= removed;
    return line.slice(removed);
  });

  if (totalDelta === 0) return null;
  const next = `${text.slice(0, lineStart)}${updatedLines.join('\n')}${text.slice(lineEnd)}`;
  const nextStart = Math.max(lineStart, start + firstLineDelta);
  const nextEnd = Math.max(nextStart, end + totalDelta);
  return { next, nextStart, nextEnd };
}

export function computeLineRange(text: string, line: number): [number, number] {
  const lines = text.split('\n');
  const targetIdx = Math.max(0, Math.min(line - 1, lines.length - 1));
  let offset = 0;
  for (let i = 0; i < targetIdx; i++) offset += lines[i].length + 1;
  return [offset, offset + (lines[targetIdx]?.length ?? 0)];
}

export function groupTemplateVariables<T extends { group: string }>(
  variables: T[]
): Array<[string, T[]]> {
  const groups = new Map<string, T[]>();
  for (const v of variables) {
    const list = groups.get(v.group) ?? [];
    list.push(v);
    groups.set(v.group, list);
  }
  return [...groups.entries()];
}

export function appendButtonRow(
  rows: TelegramInlineButtonTemplate[][],
  event: TelegramTemplateEventKey
): TelegramInlineButtonTemplate[][] {
  if (rows.length >= 8) return rows;
  return [
    ...rows,
    [{ text: '🔗 打开链接', url: event === 'emby_event' ? '{{emby_url}}' : 'https://', style: '' }],
  ];
}

export function appendButtonInRow(
  rows: TelegramInlineButtonTemplate[][],
  rowIdx: number
): TelegramInlineButtonTemplate[][] {
  return rows.map((row, idx) =>
    idx === rowIdx && row.length < 4
      ? [...row, { text: '新按钮', url: 'https://', style: '' }]
      : row
  );
}

export function patchButtonField(
  rows: TelegramInlineButtonTemplate[][],
  rowIdx: number,
  btnIdx: number,
  patch: Partial<TelegramInlineButtonTemplate>
): TelegramInlineButtonTemplate[][] {
  return rows.map((row, r) =>
    r === rowIdx ? row.map((btn, b) => (b === btnIdx ? { ...btn, ...patch } : btn)) : row
  );
}

export function deleteButtonAt(
  rows: TelegramInlineButtonTemplate[][],
  rowIdx: number,
  btnIdx: number
): TelegramInlineButtonTemplate[][] {
  return rows
    .map((row, r) => (r === rowIdx ? row.filter((_, b) => b !== btnIdx) : row))
    .filter((row) => row.length > 0);
}
