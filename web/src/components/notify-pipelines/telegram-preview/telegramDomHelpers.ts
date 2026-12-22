import type { ReactNode } from 'react';

export interface RenderCtx {
  isDark: boolean;
  posterUrl: string | null;
  renderedTopPoster: boolean;
}

export type RenderDomNodeFn = (
  node: Node,
  key: string,
  ctx: RenderCtx,
  preserveNewlines: boolean
) => ReactNode;

export function getInlineButtonClass(style: string, isDark: boolean): string {
  if (style === 'primary') {
    return isDark
      ? 'bg-[#1b3a2e]/90 text-emerald-100 border border-[#34d399]/35'
      : 'bg-surface-success-solid text-white border border-surface-success-solid';
  }
  if (style === 'success') {
    return 'bg-surface-success-solid text-white border border-surface-success-solid';
  }
  if (style === 'danger' || style === 'destructive') {
    return 'bg-surface-danger-solid text-white border border-surface-danger-solid';
  }
  return isDark
    ? 'bg-white/[0.08] text-slate-100 border border-white/[0.08]'
    : 'bg-slate-900/[0.05] text-slate-700 border border-slate-900/[0.08]';
}

export function getHeadingSizeClass(tag: string): string {
  if (tag === 'h1') return 'text-[16px]';
  if (tag === 'h2') return 'text-[14.5px]';
  if (tag === 'h3') return 'text-[13.5px]';
  return 'text-[12.5px]';
}

export function resolvePreviewImageSrc(rawSrc: string, posterUrl: string | null): string | null {
  const trimmed = rawSrc.trim();
  const resolved = trimmed.startsWith('tg://')
    ? posterUrl
    : trimmed.startsWith('http://') || trimmed.startsWith('https://') || trimmed.startsWith('/')
      ? trimmed
      : '';
  if (!resolved || resolved === '#') return null;
  return resolved;
}

export function extractPreCodeMeta(el: Element): { lang: string; text: string } {
  const codeEl = el.querySelector('code');
  const cls = codeEl?.getAttribute('class') || el.getAttribute('class') || '';
  const langMatch = /language-([a-z0-9_-]+)/i.exec(cls);
  const lang = langMatch ? langMatch[1] : '';
  const text = codeEl ? (codeEl.textContent ?? '') : (el.textContent ?? '');
  return { lang, text };
}

export function splitStandardParagraphs(html: string): string {
  if (/<(?:p|table|details|div|h[1-6]|ul|ol|footer|hr)\b/i.test(html)) {
    return html;
  }
  const trimmed = html.trim();
  if (!trimmed) return '';
  return trimmed
    .split(/\n{2,}/)
    .map((para) => {
      const p = para.trim();
      if (!p) return '';
      if (/^<(?:blockquote|pre)\b/i.test(p)) return p;
      return `<p>${p}</p>`;
    })
    .filter(Boolean)
    .join('\n');
}
