import { type ReactNode, useEffect, useMemo, useState } from 'react';
import {
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  Monitor,
  Moon,
  RectangleHorizontal,
  RectangleVertical,
  Smartphone,
  Sun,
} from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../UiPrimitives';
import type { PreviewInlineButton, TelegramRenderMode } from './telegramTemplateHelpers';

const FRIEREN_BACKDROP_URL = 'https://image.tmdb.org/t/p/w1280/rBOnrVlck7BIlGeWVlzYiZeg4l2.jpg';
const SUZUME_BACKDROP_URL = 'https://image.tmdb.org/t/p/w1280/4tdV5AeojEdbvn6VpeQrbuDlmzs.jpg';
const FRIEREN_POSTER_URL = 'https://image.tmdb.org/t/p/w780/dqZENchTd7lp5zht7BdlqM7RBhD.jpg';
const SUZUME_POSTER_URL = 'https://image.tmdb.org/t/p/w780/vIeu8WysZrTSFb2uhPViKjX9EcC.jpg';

export type TelegramPreviewDevice = 'desktop' | 'mobile';
export type TelegramPreviewTheme = 'auto' | 'dark' | 'light';
export type TelegramPosterStyle = 'backdrop' | 'poster';

function sanitizePreviewHref(raw: string): string {
  const trimmed = raw.trim();
  if (/^(?:https?:\/\/|tg:\/\/|mailto:)/i.test(trimmed)) {
    return trimmed;
  }
  return '#';
}

function SpoilerSpan({ children, isDark }: { children: ReactNode; isDark: boolean }) {
  const [revealed, setRevealed] = useState(false);
  return (
    <span
      role="button"
      tabIndex={0}
      onClick={() => setRevealed((v) => !v)}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          setRevealed((v) => !v);
        }
      }}
      title={revealed ? '点击隐藏剧透' : '点击查看剧透'}
      className={
        revealed
          ? `cursor-pointer rounded px-1 py-0.5 transition-all ${
              isDark ? 'bg-white/10 text-slate-100' : 'bg-slate-200/80 text-slate-900'
            }`
          : `cursor-pointer select-none rounded px-1 py-0.5 text-transparent transition-all ${
              isDark
                ? 'bg-slate-500/75 hover:bg-slate-400/80'
                : 'bg-slate-400/75 hover:bg-slate-500/80'
            }`
      }
    >
      {children}
    </span>
  );
}

function ExpandableQuote({
  children,
  expandable,
  isDark,
}: {
  children: ReactNode;
  expandable: boolean;
  isDark: boolean;
}) {
  const [expanded, setExpanded] = useState(!expandable);
  return (
    <div
      className={`relative rounded-lg border-l-[3px] px-2.5 py-1.5 text-[12px] leading-relaxed transition-colors ${
        isDark
          ? 'border-[#34d399] bg-[#34d399]/[0.10] text-[#dcebe4]'
          : 'border-[#059669] bg-[#059669]/[0.07] text-[#263830]'
      }`}
    >
      <span
        aria-hidden="true"
        className={`pointer-events-none absolute right-2 top-1 text-[13px] font-serif leading-none ${
          isDark ? 'text-[#34d399]/75' : 'text-[#059669]/65'
        }`}
      >
        ”
      </span>
      <div className={expandable && !expanded ? 'line-clamp-2 pr-4' : 'pr-4 space-y-1'}>
        {children}
      </div>
      {expandable && (
        <button
          type="button"
          onClick={() => setExpanded((v) => !v)}
          className={`mt-1 inline-flex items-center gap-0.5 text-[11px] font-medium hover:underline ${
            isDark ? 'text-[#5eead4]' : 'text-[#047857]'
          }`}
        >
          {expanded ? (
            <>
              <ChevronDown className="h-3 w-3" />
              收起引用
            </>
          ) : (
            <>
              <ChevronRight className="h-3 w-3" />
              展开全部
            </>
          )}
        </button>
      )}
    </div>
  );
}

function InteractiveDetails({
  summary,
  children,
  defaultOpen,
  isDark,
}: {
  summary: ReactNode;
  children: ReactNode;
  defaultOpen: boolean;
  isDark: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div
      className={`rounded-lg border transition-colors ${
        isDark
          ? 'border-white/[0.08] bg-white/[0.03]'
          : 'border-slate-900/[0.08] bg-slate-900/[0.025]'
      }`}
    >
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className={`flex w-full items-center gap-1.5 px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
          isDark
            ? 'text-slate-100 hover:bg-white/[0.03]'
            : 'text-slate-800 hover:bg-slate-900/[0.03]'
        }`}
      >
        {open ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0 opacity-70" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0 opacity-70" />
        )}
        <span className="min-w-0 truncate">{summary}</span>
      </button>
      {open && (
        <div
          className={`border-t px-2.5 py-2 text-[12px] space-y-1.5 ${
            isDark ? 'border-white/[0.06] text-slate-300' : 'border-slate-900/[0.06] text-slate-600'
          }`}
        >
          {children}
        </div>
      )}
    </div>
  );
}

function renderPreCode(lang: string, text: string, key: string, isDark: boolean): ReactNode {
  const isDiff = lang.toLowerCase() === 'diff';
  const lines = text.replace(/^\n/, '').replace(/\n$/, '').split('\n');
  return (
    <div
      key={key}
      className={`overflow-x-auto rounded-lg border px-2.5 py-2 font-mono text-[11px] leading-[1.55] ${
        isDark
          ? 'border-white/[0.08] bg-[#131b24] text-slate-200'
          : 'border-slate-900/[0.08] bg-[#f4f7fb] text-slate-700'
      }`}
    >
      {lang && (
        <div
          className={`mb-1 text-[10px] font-semibold uppercase tracking-wider ${
            isDark ? 'text-[#7a90a8]' : 'text-slate-600'
          }`}
        >
          {lang}
        </div>
      )}
      <div className="space-y-0.5">
        {lines.map((line, idx) => {
          if (isDiff && line.startsWith('+')) {
            return (
              <div
                key={idx}
                className={`whitespace-pre ${isDark ? 'text-emerald-400' : 'text-emerald-700'}`}
              >
                {line}
              </div>
            );
          }
          if (isDiff && line.startsWith('-')) {
            return (
              <div
                key={idx}
                className={`whitespace-pre ${isDark ? 'text-rose-400' : 'text-rose-700'}`}
              >
                {line}
              </div>
            );
          }
          return (
            <div
              key={idx}
              className={`whitespace-pre ${isDark ? 'text-slate-300' : 'text-slate-600'}`}
            >
              {line || '\u00A0'}
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface RenderCtx {
  isDark: boolean;
  posterUrl: string | null;
  renderedTopPoster: boolean;
}

function renderTextWithNewlines(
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

function renderDomNode(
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

  if (
    tag === 'h1' ||
    tag === 'h2' ||
    tag === 'h3' ||
    tag === 'h4' ||
    tag === 'h5' ||
    tag === 'h6'
  ) {
    const sizeCls =
      tag === 'h1'
        ? 'text-[16px]'
        : tag === 'h2'
          ? 'text-[14.5px]'
          : tag === 'h3'
            ? 'text-[13.5px]'
            : 'text-[12.5px]';
    return (
      <div
        key={key}
        className={`${sizeCls} font-semibold tracking-tight leading-snug ${
          ctx.isDark ? 'text-white' : 'text-slate-900'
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
        className={`hover:underline ${ctx.isDark ? 'text-[#71bdf8]' : 'text-[#2481cc]'}`}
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
    return (
      <div
        key={key}
        className={`overflow-x-auto rounded-lg border ${
          ctx.isDark
            ? bordered
              ? 'border-white/[0.10]'
              : 'border-white/[0.06]'
            : bordered
              ? 'border-slate-900/[0.10]'
              : 'border-slate-900/[0.06]'
        }`}
      >
        <table className="w-full border-collapse text-[12px] leading-snug">
          <tbody>
            {rowEls.map((tr, rIdx) => {
              const cells = Array.from(tr.children).filter((c) => {
                const ct = c.tagName.toLowerCase();
                return ct === 'td' || ct === 'th';
              });
              const isLastRow = rIdx === rowEls.length - 1;
              return (
                <tr
                  key={rIdx}
                  className={
                    striped && rIdx % 2 === 0
                      ? ctx.isDark
                        ? 'bg-white/[0.03]'
                        : 'bg-slate-900/[0.025]'
                      : ''
                  }
                >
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
                    return (
                      <Tag
                        key={cIdx}
                        colSpan={colSpan}
                        rowSpan={rowSpan}
                        className={`${padCls} ${borderCls} align-middle ${
                          isHeader
                            ? ctx.isDark
                              ? 'bg-white/[0.05] text-left font-medium text-slate-300'
                              : 'bg-slate-100/90 text-left font-medium text-slate-600'
                            : isLabelCol
                              ? `w-[1%] whitespace-nowrap pr-3 ${
                                  ctx.isDark ? 'text-[#8ea5bc]' : 'text-slate-500'
                                }`
                              : `break-words ${ctx.isDark ? 'text-slate-100' : 'text-slate-800'}`
                        }`}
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
          const cls =
            style === 'primary'
              ? ctx.isDark
                ? 'bg-[#1b3a2e]/90 text-emerald-100 border border-[#34d399]/35'
                : 'bg-[#2481cc] text-white border border-[#1d6fb3]'
              : style === 'success'
                ? 'bg-emerald-600/90 text-white border border-emerald-500/50'
                : style === 'danger' || style === 'destructive'
                  ? 'bg-rose-600/90 text-white border border-rose-500/50'
                  : ctx.isDark
                    ? 'bg-white/[0.08] text-slate-100 border border-white/[0.08]'
                    : 'bg-slate-900/[0.05] text-slate-700 border border-slate-900/[0.08]';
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

function splitStandardParagraphs(html: string): string {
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

export function TelegramRichPreview({
  htmlText,
  parseMode,
  isEmbyEvent,
  showEmbyButtons,
  inlineButtons,
  posterStyle = 'backdrop',
  onPosterStyleChange,
  scenarioKey,
  compact = false,
  showToolbar = true,
  className = '',
}: {
  htmlText: string;
  parseMode: TelegramRenderMode;
  isEmbyEvent: boolean;
  showEmbyButtons: boolean;
  inlineButtons?: PreviewInlineButton[][];
  posterStyle?: TelegramPosterStyle;
  onPosterStyleChange?: (next: TelegramPosterStyle) => void;
  scenarioKey?: string;
  posterTitle?: string;
  compact?: boolean;
  showToolbar?: boolean;
  className?: string;
}) {
  const [device, setDevice] = useState<TelegramPreviewDevice>('desktop');
  const [previewTheme, setPreviewTheme] = useState<TelegramPreviewTheme>('auto');
  const [docIsDark, setDocIsDark] = useState<boolean>(
    () => typeof document !== 'undefined' && document.documentElement.classList.contains('dark')
  );
  const [failedPosterUrl, setFailedPosterUrl] = useState<string | null>(null);

  useEffect(() => {
    if (typeof document === 'undefined' || typeof MutationObserver === 'undefined') return;
    const root = document.documentElement;
    const syncFromDom = () => {
      const nextDark = root.classList.contains('dark');
      setDocIsDark((prev) => {
        if (prev !== nextDark) {
          setPreviewTheme('auto');
        }
        return nextDark;
      });
    };
    syncFromDom();
    const observer = new MutationObserver(syncFromDom);
    observer.observe(root, { attributes: true, attributeFilter: ['class', 'data-theme'] });
    return () => observer.disconnect();
  }, []);

  const isDark = previewTheme === 'dark' ? true : previewTheme === 'light' ? false : docIsDark;

  const isBackdrop = posterStyle !== 'poster';

  const resolvedPosterUrl = useMemo<string | null>(() => {
    if (!isEmbyEvent) return null;
    const candidate =
      scenarioKey === 'movie'
        ? isBackdrop
          ? SUZUME_BACKDROP_URL
          : SUZUME_POSTER_URL
        : isBackdrop
          ? FRIEREN_BACKDROP_URL
          : FRIEREN_POSTER_URL;
    return failedPosterUrl === candidate ? null : candidate;
  }, [isEmbyEvent, isBackdrop, failedPosterUrl, scenarioKey]);

  const effectiveButtonRows = useMemo<PreviewInlineButton[][]>(() => {
    if (!showEmbyButtons) return [];
    if (inlineButtons !== undefined) return inlineButtons;
    if (!isEmbyEvent) return [];
    return [
      [{ text: '▶️ 在 Emby 中播放', url: '#', style: 'primary' }],
      [
        { text: '🎬 TMDB', url: '#', style: '' },
        { text: '🎞️ IMDb', url: '#', style: '' },
      ],
    ];
  }, [showEmbyButtons, inlineButtons, isEmbyEvent]);

  const showTopPoster = Boolean(resolvedPosterUrl && isEmbyEvent);

  const renderedNodes = useMemo<ReactNode[]>(() => {
    const prepared = parseMode === 'standard' ? splitStandardParagraphs(htmlText) : htmlText.trim();
    if (!prepared) return [];
    const parser = new DOMParser();
    const doc = parser.parseFromString(prepared, 'text/html');
    const ctx: RenderCtx = {
      isDark,
      posterUrl: resolvedPosterUrl,
      renderedTopPoster: showTopPoster,
    };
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
  }, [htmlText, parseMode, isDark, resolvedPosterUrl, showTopPoster]);

  return (
    <div
      className={`flex flex-col rounded-xl border transition-colors ${
        isDark ? 'border-[#1e2d26] bg-[#0f1713]' : 'border-[#cfe0d7] bg-[#e8f1ec]'
      } ${compact ? 'p-3' : 'p-3.5 sm:p-4'} ${className}`.trim()}
    >
      {showToolbar && (
        <div className="mb-2.5 shrink-0 flex flex-wrap items-center justify-between gap-1.5">
          <ToggleButtonGroup
            ariaLabel="预览设备宽度"
            className={`inline-flex items-center rounded-lg border p-0.5 text-[11px] ${
              isDark
                ? 'border-white/10 bg-[#16221c]/90 text-zinc-300'
                : 'border-emerald-950/10 bg-white/80 text-zinc-600'
            }`}
          >
            <ToggleButton
              pressed={device === 'desktop'}
              onClick={() => setDevice('desktop')}
              title="桌面端宽度预览"
              className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                device === 'desktop'
                  ? isDark
                    ? 'bg-white/15 text-white'
                    : 'bg-white text-slate-900 shadow-2xs'
                  : 'opacity-75 hover:opacity-100'
              }`}
            >
              <Monitor className="h-3 w-3" aria-hidden="true" />
              桌面
            </ToggleButton>
            <ToggleButton
              pressed={device === 'mobile'}
              onClick={() => setDevice('mobile')}
              title="手机端 360px 预览"
              className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                device === 'mobile'
                  ? isDark
                    ? 'bg-white/15 text-white'
                    : 'bg-white text-slate-900 shadow-2xs'
                  : 'opacity-75 hover:opacity-100'
              }`}
            >
              <Smartphone className="h-3 w-3" aria-hidden="true" />
              手机
            </ToggleButton>
          </ToggleButtonGroup>

          <div className="flex items-center gap-1.5">
            {isEmbyEvent && onPosterStyleChange && (
              <ToggleButtonGroup
                ariaLabel="媒体封面比例"
                className={`inline-flex items-center rounded-lg border p-0.5 text-[11px] ${
                  isDark
                    ? 'border-white/10 bg-[#16221c]/90 text-zinc-300'
                    : 'border-emerald-950/10 bg-white/80 text-zinc-600'
                }`}
              >
                <ToggleButton
                  pressed={isBackdrop}
                  onClick={() => onPosterStyleChange('backdrop')}
                  title="16:9 横版背景优先（全宽无黑边）"
                  className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                    isBackdrop
                      ? isDark
                        ? 'bg-white/15 text-white'
                        : 'bg-white text-slate-900 shadow-2xs'
                      : 'opacity-75 hover:opacity-100'
                  }`}
                >
                  <RectangleHorizontal className="h-3 w-3" aria-hidden="true" />
                  横版
                </ToggleButton>
                <ToggleButton
                  pressed={!isBackdrop}
                  onClick={() => onPosterStyleChange('poster')}
                  title="2:3 竖版海报优先"
                  className={`inline-flex min-h-[24px] items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
                    !isBackdrop
                      ? isDark
                        ? 'bg-white/15 text-white'
                        : 'bg-white text-slate-900 shadow-2xs'
                      : 'opacity-75 hover:opacity-100'
                  }`}
                >
                  <RectangleVertical className="h-3 w-3" aria-hidden="true" />
                  竖版
                </ToggleButton>
              </ToggleButtonGroup>
            )}
            <button
              type="button"
              onClick={() => setPreviewTheme(isDark ? 'light' : 'dark')}
              title={isDark ? '切换为 Telegram 浅色气泡' : '切换为 Telegram 暗色气泡'}
              aria-label={isDark ? '切换浅色气泡' : '切换暗色气泡'}
              className={`inline-flex h-6 w-6 min-h-[24px] min-w-[24px] items-center justify-center rounded-lg border transition-colors ${
                isDark
                  ? 'border-white/10 bg-[#16221c]/90 text-amber-300 hover:bg-[#1e2f26]'
                  : 'border-emerald-950/10 bg-white/80 text-zinc-600 hover:bg-white'
              }`}
            >
              {isDark ? (
                <Sun className="h-3.5 w-3.5" aria-hidden="true" />
              ) : (
                <Moon className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </button>
          </div>
        </div>
      )}

      <div
        className={`w-full mx-auto my-auto py-1 space-y-1.5 transition-[max-width] duration-200 ${
          device === 'mobile' ? 'max-w-[300px]' : 'max-w-[392px]'
        }`}
      >
        <div
          className={`overflow-hidden rounded-[16px] rounded-tl-[5px] border transition-colors ${
            isDark
              ? 'border-white/[0.08] bg-[#182533] shadow-[0_8px_24px_rgba(0,0,0,0.34)]'
              : 'border-slate-900/[0.08] bg-white shadow-[0_8px_24px_rgba(30,64,115,0.10)]'
          }`}
        >
          {showTopPoster && resolvedPosterUrl && (
            <div
              className={`relative w-full overflow-hidden bg-slate-900 ${
                isBackdrop ? 'aspect-video' : 'h-[220px]'
              }`}
            >
              {!isBackdrop && (
                <img
                  src={resolvedPosterUrl}
                  alt=""
                  aria-hidden="true"
                  referrerPolicy="no-referrer"
                  className="pointer-events-none absolute inset-0 h-full w-full scale-110 object-cover opacity-65 blur-xl"
                />
              )}
              <img
                src={resolvedPosterUrl}
                alt="Emby 媒体封面预览"
                referrerPolicy="no-referrer"
                onError={() => setFailedPosterUrl(resolvedPosterUrl)}
                className={
                  isBackdrop
                    ? 'block h-full w-full object-cover'
                    : 'relative z-10 mx-auto block h-full w-auto max-w-full object-contain'
                }
              />
            </div>
          )}

          <div
            className={`px-3.5 py-2.5 text-[12.5px] leading-[1.5] space-y-2 ${
              isDark ? 'text-[#d8e5f2]' : 'text-[#243240]'
            }`}
          >
            {renderedNodes.length > 0 ? (
              renderedNodes
            ) : (
              <div className={`text-xs italic ${isDark ? 'text-[#8ea5bc]' : 'text-slate-600'}`}>
                模板内容为空
              </div>
            )}
            <div
              className={`flex items-center justify-end gap-1.5 pt-0.5 text-[10.5px] tabular-nums ${
                isDark ? 'text-[#8ea5bc]' : 'text-slate-600'
              }`}
            >
              <span>{parseMode === 'rich' ? 'Rich' : 'HTML'}</span>
              <span>·</span>
              <span>09:46</span>
            </div>
          </div>
        </div>

        {effectiveButtonRows.length > 0 && (
          <div className="space-y-1.5">
            {effectiveButtonRows.map((row, rowIdx) => (
              <div
                key={`kb-row-${rowIdx}`}
                className="grid gap-1.5"
                style={{ gridTemplateColumns: `repeat(${row.length}, minmax(0, 1fr))` }}
              >
                {row.map((btn, btnIdx) => {
                  const styleKey = (btn.style ?? '').trim().toLowerCase();
                  const colorCls =
                    styleKey === 'primary'
                      ? isDark
                        ? 'border border-[#5aa2e0]/30 bg-[#254b70]/90 text-[#e8f4ff]'
                        : 'border border-[#2481cc]/25 bg-[#2481cc]/90 text-white shadow-[0_2px_8px_rgba(36,129,204,0.22)]'
                      : styleKey === 'success'
                        ? isDark
                          ? 'border border-emerald-400/30 bg-emerald-700/85 text-emerald-50'
                          : 'border border-emerald-600/25 bg-emerald-600/90 text-white shadow-[0_2px_8px_rgba(5,150,105,0.20)]'
                        : styleKey === 'danger'
                          ? isDark
                            ? 'border border-rose-400/30 bg-rose-700/85 text-rose-50'
                            : 'border border-rose-600/25 bg-rose-600/90 text-white shadow-[0_2px_8px_rgba(225,29,72,0.20)]'
                          : isDark
                            ? 'border border-white/[0.08] bg-[#1d2c3d]/90 text-[#dbe8f5]'
                            : 'border border-slate-900/[0.08] bg-white/85 text-slate-700';
                  return (
                    <div
                      key={`kb-btn-${rowIdx}-${btnIdx}`}
                      title={btn.url}
                      className={`relative truncate rounded-[11px] px-3 py-1.5 pr-6 text-center text-[11.5px] font-medium backdrop-blur-xs transition-colors ${colorCls}`}
                    >
                      <span className="truncate">{btn.text}</span>
                      <ArrowUpRight className="absolute right-2 top-2 h-3 w-3 opacity-65" />
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
