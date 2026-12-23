import type { ReactNode } from 'react';
import type { PreviewInlineButton, TelegramRenderMode } from '../telegram-templates/templateEngine';
import {
  FRIEREN_BACKDROP_DATA_URI,
  FRIEREN_POSTER_DATA_URI,
  SUZUME_BACKDROP_DATA_URI,
  SUZUME_POSTER_DATA_URI,
} from '../telegramPreviewPlaceholders';
import { renderDomNode, splitStandardParagraphs, type RenderCtx } from './renderTelegramDom';

export type TelegramPreviewDevice = 'desktop' | 'mobile';
export type TelegramPreviewTheme = 'auto' | 'dark' | 'light';
export type TelegramPosterStyle = 'backdrop' | 'poster';

const DEFAULT_EMBY_PREVIEW_BUTTONS: PreviewInlineButton[][] = [
  [{ text: '▶️ 在 Emby 中播放', url: '#', style: 'primary' }],
  [
    { text: '🎬 TMDB', url: '#', style: '' },
    { text: '🎞️ IMDb', url: '#', style: '' },
  ],
];

export function resolvePreviewPosterUrl(
  isEmbyEvent: boolean,
  isBackdrop: boolean,
  scenarioKey: string | undefined,
  failedPosterUrl: string | null
): string | null {
  if (!isEmbyEvent) return null;
  const candidate =
    scenarioKey === 'movie'
      ? isBackdrop
        ? SUZUME_BACKDROP_DATA_URI
        : SUZUME_POSTER_DATA_URI
      : isBackdrop
        ? FRIEREN_BACKDROP_DATA_URI
        : FRIEREN_POSTER_DATA_URI;
  return failedPosterUrl === candidate ? null : candidate;
}

export function resolveEffectiveButtonRows(
  showEmbyButtons: boolean,
  inlineButtons: PreviewInlineButton[][] | undefined,
  isEmbyEvent: boolean
): PreviewInlineButton[][] {
  if (!showEmbyButtons) return [];
  if (inlineButtons !== undefined) return inlineButtons;
  if (!isEmbyEvent) return [];
  return DEFAULT_EMBY_PREVIEW_BUTTONS;
}

export function parseTelegramPreviewNodes(
  htmlText: string,
  parseMode: TelegramRenderMode,
  ctx: RenderCtx
): ReactNode[] {
  const prepared = parseMode === 'standard' ? splitStandardParagraphs(htmlText) : htmlText.trim();
  if (!prepared) return [];
  const parser = new DOMParser();
  const doc = parser.parseFromString(prepared, 'text/html');
  const nodes: ReactNode[] = [];
  doc.body.childNodes.forEach((child, idx) => {
    const rendered = renderDomNode(child, `root-${idx}`, ctx, parseMode === 'standard');
    if (
      rendered !== null &&
      rendered !== undefined &&
      rendered !== false &&
      !(typeof rendered === 'string' && rendered.trim() === '')
    ) {
      nodes.push(rendered);
    }
  });
  return nodes;
}

export function getKeyboardButtonClass(style: string | undefined, isDark: boolean): string {
  const styleKey = (style ?? '').trim().toLowerCase();
  if (styleKey === 'primary') {
    return isDark
      ? 'border border-[#34d399]/35 bg-[#1b3a2e]/90 text-emerald-100'
      : 'border border-surface-success-solid bg-surface-success-solid text-white';
  }
  if (styleKey === 'success') {
    return isDark
      ? 'border border-emerald-400/30 bg-emerald-700/85 text-emerald-50'
      : 'border border-surface-success-solid bg-surface-success-solid text-white';
  }
  if (styleKey === 'danger') {
    return isDark
      ? 'border border-rose-400/30 bg-rose-700/85 text-rose-50'
      : 'border border-surface-danger-solid bg-surface-danger-solid text-white';
  }
  return isDark
    ? 'border border-white/[0.08] bg-[#1d2c3d]/90 text-[#dbe8f5]'
    : 'border border-slate-900/[0.08] bg-white/85 text-slate-700';
}
