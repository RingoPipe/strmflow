import type { ReactNode } from 'react';
import { ExpandableQuote, renderPreCode } from './previewBlocks';
import { renderInlineElement } from './renderTelegramInlineElements';
import {
  renderButtonRowElement,
  renderDetailsElement,
  renderListElement,
  renderTableElement,
} from './renderTelegramStructuredBlocks';
import {
  extractPreCodeMeta,
  getHeadingSizeClass,
  resolvePreviewImageSrc,
  splitStandardParagraphs as splitParagraphs,
  type RenderCtx,
} from './telegramDomHelpers';

export type { RenderCtx };

export function splitStandardParagraphs(html: string): string {
  return splitParagraphs(html);
}

export function renderTextWithNewlines(
  text: string,
  keyPrefix: string,
  preserveBreaks: boolean
): ReactNode {
  if (!preserveBreaks || !text.includes('\n')) return text;
  const parts = text.split('\n');
  const out: ReactNode[] = [];
  parts.forEach((seg, idx) => {
    if (idx > 0) out.push(<br key={`${keyPrefix}-br-${idx}`} />);
    if (seg) out.push(seg);
  });
  return out;
}

export function renderDomNode(
  node: Node,
  key: string,
  ctx: RenderCtx,
  preserveNewlines: boolean
): ReactNode {
  if (node.nodeType === 3) {
    const val = node.nodeValue ?? '';
    if (!val) return null;
    if (!preserveNewlines && /^\s+$/.test(val)) return ' ';
    return renderTextWithNewlines(val, key, preserveNewlines);
  }
  if (node.nodeType !== 1) return null;
  const el = node as Element;
  const tag = el.tagName.toLowerCase();

  const renderChildren = (keepBreaks = preserveNewlines): ReactNode[] => {
    const list: ReactNode[] = [];
    el.childNodes.forEach((child, idx) => {
      const rendered = renderDomNode(child, `${key}-${idx}`, ctx, keepBreaks);
      if (rendered !== null && rendered !== undefined && rendered !== false) {
        list.push(rendered);
      }
    });
    return list;
  };

  if (tag === 'img') {
    if (ctx.renderedTopPoster) return null;
    const resolved = resolvePreviewImageSrc(el.getAttribute('src') || '', ctx.posterUrl);
    if (!resolved) return null;
    return (
      <div key={key} className="overflow-hidden rounded-lg">
        <img
          src={resolved}
          alt={el.getAttribute('alt') || '预览封面'}
          referrerPolicy="no-referrer"
          className="aspect-[16/9] w-full object-cover block"
        />
      </div>
    );
  }

  if (tag === 'br') return <br key={key} />;
  if (tag === 'hr') {
    return (
      <hr
        key={key}
        className={ctx.isDark ? 'border-white/[0.08] my-1.5' : 'border-slate-900/[0.08] my-1.5'}
      />
    );
  }

  if (/^h[1-6]$/.test(tag)) {
    return (
      <div
        key={key}
        className={`${getHeadingSizeClass(tag)} font-semibold tracking-tight leading-snug ${
          ctx.isDark ? 'text-[#ebecf0]' : 'text-slate-900'
        }`}
      >
        {renderChildren(false)}
      </div>
    );
  }

  if (tag === 'p' || tag === 'div') {
    const kids = renderChildren(true);
    if (kids.length === 0) return null;
    return (
      <p key={key} className="break-words leading-[1.5]">
        {kids}
      </p>
    );
  }

  const inlineNode = renderInlineElement(tag, el, key, ctx, renderChildren);
  if (inlineNode !== undefined) return inlineNode;

  if (tag === 'pre') {
    const { lang, text } = extractPreCodeMeta(el);
    return renderPreCode(lang, text, key, ctx.isDark);
  }

  if (tag === 'blockquote') {
    const expandable = el.hasAttribute('expandable');
    return (
      <ExpandableQuote key={key} expandable={expandable} isDark={ctx.isDark}>
        {renderChildren(true)}
      </ExpandableQuote>
    );
  }

  if (tag === 'details') return renderDetailsElement(el, key, ctx, renderDomNode);
  if (tag === 'table') return renderTableElement(el, key, ctx, renderDomNode);
  if (tag === 'ul' || tag === 'ol') return renderListElement(el, tag, key, ctx, renderDomNode);
  if (tag === 'tg-button-row') return renderButtonRowElement(el, key, ctx);

  if (tag === 'footer') {
    return (
      <div
        key={key}
        className={`pt-0.5 text-[11px] ${ctx.isDark ? 'text-[#7b93ab]' : 'text-slate-600'}`}
      >
        {renderChildren(false)}
      </div>
    );
  }

  return <span key={key}>{renderChildren()}</span>;
}
