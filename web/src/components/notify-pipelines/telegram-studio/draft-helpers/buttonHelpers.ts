import type { TelegramInlineButtonTemplate } from '../../../../types/config';
import type { TelegramTemplateEventKey } from '../../telegramTemplateHelpers';
import { isSafeTelegramButtonUrl } from '../../validationHelpers';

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

export function hasUnsafeTelegramButtonUrl(rows: TelegramInlineButtonTemplate[][]): boolean {
  return rows.some((row) =>
    row.some((btn) => {
      const url = btn.url.trim();
      return url.length > 0 && !isSafeTelegramButtonUrl(url);
    })
  );
}

export function serializeButtons(rows: TelegramInlineButtonTemplate[][]): string {
  return JSON.stringify(rows);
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
