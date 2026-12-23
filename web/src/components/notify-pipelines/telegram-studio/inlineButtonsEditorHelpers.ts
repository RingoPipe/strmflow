import type { TelegramInlineButtonTemplate } from '../../../types/config';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';

export {
  appendButtonInRow,
  appendButtonRow,
  deleteButtonAt,
  patchButtonField,
} from './draft-helpers/buttonHelpers';

export const MAX_INLINE_BUTTON_ROWS = 8;
export const MAX_INLINE_BUTTONS_PER_ROW = 4;

export interface ButtonStyleOption {
  value: string;
  label: string;
}

export const BUTTON_STYLE_OPTIONS: readonly ButtonStyleOption[] = [
  { value: '', label: '默认' },
  { value: 'primary', label: '主色蓝' },
  { value: 'success', label: '成功绿' },
  { value: 'danger', label: '警示红' },
];

export interface QuickUrlChip {
  label: string;
  token: string;
}

export const EMBY_URL_QUICK_CHIPS: readonly QuickUrlChip[] = [
  { label: 'Emby 播放', token: '{{emby_url}}' },
  { label: 'TMDB', token: '{{tmdb_url}}' },
  { label: 'IMDb', token: '{{imdb_url}}' },
];

export function canAddButtonRow(rowCount: number): boolean {
  return rowCount < MAX_INLINE_BUTTON_ROWS;
}

export function canAddButtonInRow(rowLength: number): boolean {
  return rowLength < MAX_INLINE_BUTTONS_PER_ROW;
}

export function getQuickUrlChips(event: TelegramTemplateEventKey): readonly QuickUrlChip[] {
  return event === 'emby_event' ? EMBY_URL_QUICK_CHIPS : [];
}

export function removeButtonRowAt(
  rows: TelegramInlineButtonTemplate[][],
  rowIdx: number
): TelegramInlineButtonTemplate[][] {
  return rows.filter((_, index) => index !== rowIdx);
}
