import { interpolateRawVars, resolveIfBlocks } from './renderer';
import type { PreviewInlineButton, TelegramTemplateEventKey } from './types';

export function getDefaultInlineButtons(event: TelegramTemplateEventKey): PreviewInlineButton[][] {
  if (event === 'emby_event') {
    return [
      [{ text: '▶️ 在 Emby 中播放', url: '{{emby_url}}', style: 'primary' }],
      [
        { text: '🎬 TMDB', url: '{{tmdb_url}}', style: '' },
        { text: '🎞️ IMDb', url: '{{imdb_url}}', style: '' },
      ],
    ];
  }
  return [];
}

export function cloneInlineButtonRows(rows: PreviewInlineButton[][]): PreviewInlineButton[][] {
  return rows.map((row) => row.map((btn) => ({ ...btn, style: btn.style ?? '' })));
}

export function inlineButtonsEqual(
  a: PreviewInlineButton[][],
  b: PreviewInlineButton[][]
): boolean {
  if (a.length !== b.length) return false;
  return a.every((rowA, ri) => {
    const rowB = b[ri];
    if (rowA.length !== rowB.length) return false;
    return rowA.every(
      (btnA, bi) =>
        btnA.text.trim() === rowB[bi].text.trim() &&
        btnA.url.trim() === rowB[bi].url.trim() &&
        (btnA.style ?? '').trim() === (rowB[bi].style ?? '').trim()
    );
  });
}

export function resolveInlineButtonsWithVars(
  rows: PreviewInlineButton[][],
  vars: Record<string, string>
): PreviewInlineButton[][] {
  const out: PreviewInlineButton[][] = [];
  for (const row of rows.slice(0, 8)) {
    const renderedRow: PreviewInlineButton[] = [];
    for (const btn of row.slice(0, 4)) {
      const text = resolveIfBlocks(btn.text, vars);
      const renderedText = interpolateRawVars(text, vars).trim();
      const url = interpolateRawVars(resolveIfBlocks(btn.url, vars), vars).trim();
      if (!renderedText || !url || /\s/.test(url)) continue;
      let validUrl = false;
      try {
        const parsed = new URL(url);
        validUrl =
          parsed.protocol === 'tg:' ||
          ((parsed.protocol === 'https:' || parsed.protocol === 'http:') &&
            parsed.hostname.length > 0);
      } catch {
        validUrl = false;
      }
      if (!validUrl) continue;
      renderedRow.push({ text: renderedText, url, style: btn.style ?? '' });
    }
    if (renderedRow.length > 0) {
      out.push(renderedRow);
    }
  }
  return out;
}
