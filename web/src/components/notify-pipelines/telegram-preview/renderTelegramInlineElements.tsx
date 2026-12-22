import type { ReactNode } from 'react';
import { SpoilerSpan, sanitizePreviewHref } from './previewBlocks';
import type { RenderCtx } from './telegramDomHelpers';

export function renderInlineElement(
  tag: string,
  el: Element,
  key: string,
  ctx: RenderCtx,
  renderChildren: (keepBreaks?: boolean) => ReactNode[]
): ReactNode | undefined {
  if (tag === 'b' || tag === 'strong') {
    return (
      <strong
        key={key}
        className={`font-semibold ${ctx.isDark ? 'text-slate-50' : 'text-slate-900'}`}
      >
        {renderChildren()}
      </strong>
    );
  }

  if (tag === 'i' || tag === 'em') {
    return (
      <em key={key} className={`italic ${ctx.isDark ? 'text-slate-300' : 'text-slate-600'}`}>
        {renderChildren()}
      </em>
    );
  }

  if (tag === 'u' || tag === 'ins') {
    return (
      <span key={key} className="underline underline-offset-2">
        {renderChildren()}
      </span>
    );
  }

  if (tag === 's' || tag === 'strike' || tag === 'del') {
    return (
      <span
        key={key}
        className={`line-through ${ctx.isDark ? 'text-slate-400' : 'text-slate-600'}`}
      >
        {renderChildren()}
      </span>
    );
  }

  if (tag === 'mark') {
    return (
      <mark
        key={key}
        className={`rounded px-1 py-0.5 font-medium ${
          ctx.isDark ? 'bg-amber-400/20 text-amber-200' : 'bg-amber-300/45 text-slate-900'
        }`}
      >
        {renderChildren()}
      </mark>
    );
  }

  if (tag === 'code') {
    return (
      <code
        key={key}
        className={`rounded px-1.5 py-0.5 font-mono text-[11px] ${
          ctx.isDark ? 'bg-white/[0.09] text-[#9bd1ff]' : 'bg-slate-900/[0.06] text-[#1c5fa8]'
        }`}
      >
        {el.textContent ?? ''}
      </code>
    );
  }

  if (tag === 'a') {
    const href = sanitizePreviewHref(el.getAttribute('href') || '');
    return (
      <a
        key={key}
        href={href}
        target="_blank"
        rel="noreferrer"
        onClick={(e) => e.preventDefault()}
        className={`hover:underline ${ctx.isDark ? 'text-emerald-300' : 'text-emerald-700'}`}
      >
        {renderChildren()}
      </a>
    );
  }

  if (tag === 'tg-spoiler') {
    return (
      <SpoilerSpan key={key} isDark={ctx.isDark}>
        {renderChildren()}
      </SpoilerSpan>
    );
  }

  if (tag === 'tg-time') {
    const unix = el.getAttribute('unix');
    return (
      <span
        key={key}
        title={unix ? `Unix: ${unix}` : undefined}
        className="underline decoration-dotted decoration-current/50 underline-offset-2"
      >
        {el.textContent ?? ''}
      </span>
    );
  }

  return undefined;
}
