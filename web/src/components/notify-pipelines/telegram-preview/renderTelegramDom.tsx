import type { ReactNode } from 'react';
import { ArrowUpRight } from 'lucide-react';
import {
  ExpandableQuote,
  InteractiveDetails,
  SpoilerSpan,
  renderPreCode,
  sanitizePreviewHref,
} from './previewBlocks';

export interface RenderCtx {
  isDark: boolean;
  posterUrl: string | null;
  renderedTopPoster: boolean;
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

function getInlineButtonClass(style: string, isDark: boolean): string {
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

function getHeadingSizeClass(tag: string): string {
  if (tag === 'h1') return 'text-[16px]';
  if (tag === 'h2') return 'text-[14.5px]';
  if (tag === 'h3') return 'text-[13.5px]';
  return 'text-[12.5px]';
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
    const rawSrc = (el.getAttribute('src') || '').trim();
    const resolved = rawSrc.startsWith('tg://')
      ? ctx.posterUrl
      : rawSrc.startsWith('http://') || rawSrc.startsWith('https://') || rawSrc.startsWith('/')
        ? rawSrc
        : '';
    if (!resolved || resolved === '#') return null;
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

  if (tag === 'pre') {
    const codeEl = el.querySelector('code');
    const cls = codeEl?.getAttribute('class') || el.getAttribute('class') || '';
    const langMatch = /language-([a-z0-9_-]+)/i.exec(cls);
    const lang = langMatch ? langMatch[1] : '';
    const text = codeEl ? (codeEl.textContent ?? '') : (el.textContent ?? '');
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

  if (tag === 'details') {
    let summaryNode: ReactNode = '展开详情';
    const bodyNodes: ReactNode[] = [];
    el.childNodes.forEach((child, idx) => {
      if (child.nodeType === 1 && (child as Element).tagName.toLowerCase() === 'summary') {
        const sKids: ReactNode[] = [];
        child.childNodes.forEach((sc, sIdx) => {
          const r = renderDomNode(sc, `${key}-sum-${sIdx}`, ctx, false);
          if (r !== null && r !== undefined) sKids.push(r);
        });
        summaryNode = sKids.length > 0 ? sKids : '展开详情';
      } else {
        const r = renderDomNode(child, `${key}-det-${idx}`, ctx, true);
        if (r !== null && r !== undefined && r !== ' ') bodyNodes.push(r);
      }
    });
    return (
      <InteractiveDetails key={key} summary={summaryNode} defaultOpen isDark={ctx.isDark}>
        {bodyNodes}
      </InteractiveDetails>
    );
  }

  if (tag === 'table') {
    const bordered = el.hasAttribute('bordered') || el.hasAttribute('border');
    const striped = el.hasAttribute('striped');
    const compactTbl = el.hasAttribute('compact');
    const rowEls = Array.from(el.querySelectorAll('tr'));
    const wrapperBorder = ctx.isDark
      ? bordered
        ? 'border-white/[0.10]'
        : 'border-white/[0.06]'
      : bordered
        ? 'border-slate-900/[0.10]'
        : 'border-slate-900/[0.06]';
    return (
      <div key={key} className={`overflow-x-auto rounded-lg border ${wrapperBorder}`}>
        <table className="w-full border-collapse text-[12px] leading-snug">
          <tbody>
            {rowEls.map((tr, rIdx) => {
              const cells = Array.from(tr.children).filter((c) => {
                const ct = c.tagName.toLowerCase();
                return ct === 'td' || ct === 'th';
              });
              const isLastRow = rIdx === rowEls.length - 1;
              const stripeCls =
                striped && rIdx % 2 === 0
                  ? ctx.isDark
                    ? 'bg-white/[0.03]'
                    : 'bg-slate-900/[0.025]'
                  : '';
              return (
                <tr key={rIdx} className={stripeCls}>
                  {cells.map((cell, cIdx) => {
                    const isHeader = cell.tagName.toLowerCase() === 'th';
                    const colSpan = Number(cell.getAttribute('colspan') || '1') || 1;
                    const rowSpan = Number(cell.getAttribute('rowspan') || '1') || 1;
                    const isLabelCol = !isHeader && cells.length >= 2 && cIdx % 2 === 0;
                    const padCls = compactTbl ? 'px-2.5 py-1.5' : 'px-3 py-2';
                    const borderCls =
                      !isLastRow && bordered
                        ? ctx.isDark
                          ? 'border-b border-white/[0.07]'
                          : 'border-b border-slate-900/[0.07]'
                        : '';
                    const cellKids: ReactNode[] = [];
                    cell.childNodes.forEach((cc, ccIdx) => {
                      const r = renderDomNode(cc, `${key}-r${rIdx}-c${cIdx}-${ccIdx}`, ctx, false);
                      if (r !== null && r !== undefined) cellKids.push(r);
                    });
                    const Tag = isHeader ? 'th' : 'td';
                    const toneCls = isHeader
                      ? ctx.isDark
                        ? 'bg-white/[0.05] text-left font-medium text-slate-300'
                        : 'bg-slate-100/90 text-left font-medium text-slate-600'
                      : isLabelCol
                        ? `w-[1%] whitespace-nowrap pr-3 ${
                            ctx.isDark ? 'text-[#8ea5bc]' : 'text-slate-500'
                          }`
                        : `break-words ${ctx.isDark ? 'text-slate-100' : 'text-slate-800'}`;
                    return (
                      <Tag
                        key={cIdx}
                        colSpan={colSpan}
                        rowSpan={rowSpan}
                        className={`${padCls} ${borderCls} align-middle ${toneCls}`}
                      >
                        {cellKids}
                      </Tag>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    );
  }

  if (tag === 'ul' || tag === 'ol') {
    const ListTag = tag === 'ol' ? 'ol' : 'ul';
    const liEls = Array.from(el.children).filter((c) => c.tagName.toLowerCase() === 'li');
    return (
      <ListTag
        key={key}
        className={`${tag === 'ol' ? 'list-decimal' : 'list-disc'} pl-4 space-y-0.5 text-[12px]`}
      >
        {liEls.map((li, idx) => {
          const kids: ReactNode[] = [];
          li.childNodes.forEach((c, cIdx) => {
            const r = renderDomNode(c, `${key}-li${idx}-${cIdx}`, ctx, false);
            if (r !== null && r !== undefined) kids.push(r);
          });
          return (
            <li key={idx} className="break-words">
              {kids}
            </li>
          );
        })}
      </ListTag>
    );
  }

  if (tag === 'tg-button-row') {
    const btns = Array.from(el.querySelectorAll('tg-button'));
    if (btns.length === 0) return null;
    return (
      <div
        key={key}
        className="grid gap-1.5 pt-1"
        style={{
          gridTemplateColumns: `repeat(${Math.min(btns.length, 4)}, minmax(0, 1fr))`,
        }}
      >
        {btns.map((btn, idx) => {
          const style = (btn.getAttribute('style') || '').toLowerCase();
          const hasUrl = Boolean(btn.getAttribute('url'));
          const cls = getInlineButtonClass(style, ctx.isDark);
          return (
            <div
              key={idx}
              className={`relative rounded-lg px-2.5 py-1.5 text-center text-[11.5px] font-medium ${cls}`}
            >
              <span>{(btn.textContent || '').trim()}</span>
              {hasUrl && (
                <ArrowUpRight className="absolute right-1.5 top-1.5 h-2.5 w-2.5 opacity-60" />
              )}
            </div>
          );
        })}
      </div>
    );
  }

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
