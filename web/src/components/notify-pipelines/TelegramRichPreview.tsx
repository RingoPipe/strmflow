import { type ReactNode, useMemo, useState } from 'react';
import { Film, Send } from 'lucide-react';
import type { TelegramRenderMode } from './telegramTemplateHelpers';

function stripHtmlTags(raw: string): string {
  return raw
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<\/(p|div|li|tr|h[1-6]|footer|details|blockquote)>/gi, '\n')
    .replace(/<[^>]+>/g, '')
    .replace(/&quot;/g, '"')
    .replace(/&gt;/g, '>')
    .replace(/&lt;/g, '<')
    .replace(/&amp;/g, '&')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

function sanitizePreviewHref(raw: string): string {
  const trimmed = raw.trim();
  if (/^(?:https?:\/\/|tg:\/\/|mailto:)/i.test(trimmed)) {
    return trimmed;
  }
  return '#';
}

function unescapeEntities(raw: string): string {
  return raw
    .replace(/&quot;/g, '"')
    .replace(/&gt;/g, '>')
    .replace(/&lt;/g, '<')
    .replace(/&amp;/g, '&')
    .replace(/&#160;/g, '\u00A0')
    .replace(/&nbsp;/g, '\u00A0');
}

function SpoilerSpan({ children }: { children: ReactNode }) {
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
          ? 'cursor-pointer rounded bg-slate-200/70 dark:bg-white/10 px-1 py-0.5 text-ink-primary transition-all'
          : 'cursor-pointer select-none rounded bg-slate-400/70 dark:bg-slate-600/80 px-1 py-0.5 text-transparent hover:bg-slate-400/90 transition-all'
      }
    >
      {children}
    </span>
  );
}

function renderInlineHtml(raw: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  const tokenRe =
    /(<br\s*\/?>|<a\s+[^>]*>[\s\S]*?<\/a>|<b>[\s\S]*?<\/b>|<strong>[\s\S]*?<\/strong>|<i>[\s\S]*?<\/i>|<em>[\s\S]*?<\/em>|<u>[\s\S]*?<\/u>|<ins>[\s\S]*?<\/ins>|<s>[\s\S]*?<\/s>|<strike>[\s\S]*?<\/strike>|<del>[\s\S]*?<\/del>|<code>[\s\S]*?<\/code>|<mark>[\s\S]*?<\/mark>|<tg-spoiler>[\s\S]*?<\/tg-spoiler>|<tg-time[^>]*>[\s\S]*?<\/tg-time>)/gi;
  let last = 0;
  let k = 0;
  let m = tokenRe.exec(raw);
  while (m !== null) {
    if (m.index > last) {
      nodes.push(unescapeEntities(raw.slice(last, m.index)));
    }
    const seg = m[0];
    const lower = seg.toLowerCase();
    if (lower.startsWith('<br')) {
      nodes.push(<br key={`br-${k++}`} />);
    } else if (lower.startsWith('<a ')) {
      const hrefMatch = /href\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(seg);
      const href = sanitizePreviewHref(hrefMatch ? hrefMatch[1] || hrefMatch[2] || '' : '');
      const inner = seg.replace(/^<a\s+[^>]*>/i, '').replace(/<\/a>$/i, '');
      nodes.push(
        <a
          key={`a-${k++}`}
          href={href}
          target="_blank"
          rel="noreferrer"
          onClick={(e) => e.preventDefault()}
          className="text-ink-info hover:underline"
        >
          {renderInlineHtml(inner)}
        </a>
      );
    } else if (lower.startsWith('<b>') || lower.startsWith('<strong>')) {
      const inner = seg.replace(/^<(?:b|strong)>/i, '').replace(/<\/(?:b|strong)>$/i, '');
      nodes.push(
        <strong key={`b-${k++}`} className="font-semibold text-ink-primary">
          {renderInlineHtml(inner)}
        </strong>
      );
    } else if (lower.startsWith('<i>') || lower.startsWith('<em>')) {
      const inner = seg.replace(/^<(?:i|em)>/i, '').replace(/<\/(?:i|em)>$/i, '');
      nodes.push(
        <em key={`i-${k++}`} className="italic text-ink-secondary">
          {renderInlineHtml(inner)}
        </em>
      );
    } else if (lower.startsWith('<u>') || lower.startsWith('<ins>')) {
      const inner = seg.replace(/^<(?:u|ins)>/i, '').replace(/<\/(?:u|ins)>$/i, '');
      nodes.push(
        <span key={`u-${k++}`} className="underline underline-offset-2">
          {renderInlineHtml(inner)}
        </span>
      );
    } else if (
      lower.startsWith('<s>') ||
      lower.startsWith('<strike>') ||
      lower.startsWith('<del>')
    ) {
      const inner = seg.replace(/^<(?:s|strike|del)>/i, '').replace(/<\/(?:s|strike|del)>$/i, '');
      nodes.push(
        <span key={`s-${k++}`} className="line-through text-ink-muted">
          {renderInlineHtml(inner)}
        </span>
      );
    } else if (lower.startsWith('<mark>')) {
      const inner = seg.replace(/^<mark>/i, '').replace(/<\/mark>$/i, '');
      nodes.push(
        <mark
          key={`m-${k++}`}
          className="rounded bg-amber-300/45 dark:bg-amber-400/20 px-1 py-0.5 font-medium text-ink-primary"
        >
          {renderInlineHtml(inner)}
        </mark>
      );
    } else if (lower.startsWith('<tg-spoiler>')) {
      const inner = seg.replace(/^<tg-spoiler>/i, '').replace(/<\/tg-spoiler>$/i, '');
      nodes.push(<SpoilerSpan key={`sp-${k++}`}>{renderInlineHtml(inner)}</SpoilerSpan>);
    } else if (lower.startsWith('<code>')) {
      const inner = seg.replace(/^<code>/i, '').replace(/<\/code>$/i, '');
      nodes.push(
        <code
          key={`c-${k++}`}
          className="rounded bg-slate-900/[0.06] dark:bg-white/[0.09] px-1.5 py-0.5 font-mono text-[11px] text-ink-primary"
        >
          {unescapeEntities(inner)}
        </code>
      );
    } else if (lower.startsWith('<tg-time')) {
      const inner = seg.replace(/^<tg-time[^>]*>/i, '').replace(/<\/tg-time>$/i, '');
      nodes.push(
        <span
          key={`t-${k++}`}
          className="underline decoration-dotted decoration-ink-muted/70 underline-offset-2"
        >
          {unescapeEntities(inner)}
        </span>
      );
    }
    last = m.index + seg.length;
    m = tokenRe.exec(raw);
  }
  if (last < raw.length) {
    nodes.push(unescapeEntities(raw.slice(last)));
  }
  return nodes;
}

interface ParsedCell {
  isHeader: boolean;
  colSpan: number;
  html: string;
}

interface ParsedButton {
  text: string;
  style: string;
}

type PreviewBlock =
  | { kind: 'heading'; level: number; html: string }
  | { kind: 'paragraph'; html: string }
  | { kind: 'pre'; lang: string; text: string }
  | { kind: 'quote'; html: string; expandable: boolean }
  | { kind: 'details'; summary: string; html: string }
  | { kind: 'table'; bordered: boolean; striped: boolean; rows: ParsedCell[][] }
  | { kind: 'list'; ordered: boolean; items: string[] }
  | { kind: 'button_row'; buttons: ParsedButton[] }
  | { kind: 'hr' }
  | { kind: 'footer'; html: string }
  | { kind: 'text'; text: string };

function parseBlocks(raw: string): PreviewBlock[] {
  const cleaned = raw.replace(/<img\b[^>]*>/gi, '').trim();
  if (!cleaned) return [];
  const out: PreviewBlock[] = [];
  const blockRe =
    /(<h[1-6]\b[^>]*>[\s\S]*?<\/h[1-6]>|<table\b[^>]*>[\s\S]*?<\/table>|<details\b[^>]*>[\s\S]*?<\/details>|<pre\b[^>]*>[\s\S]*?<\/pre>|<blockquote\b[^>]*>[\s\S]*?<\/blockquote>|<ul\b[^>]*>[\s\S]*?<\/ul>|<ol\b[^>]*>[\s\S]*?<\/ol>|<tg-button-row\b[^>]*>[\s\S]*?<\/tg-button-row>|<p\b[^>]*>[\s\S]*?<\/p>|<hr\s*\/?>|<footer\b[^>]*>[\s\S]*?<\/footer>)/gi;

  let last = 0;
  let m = blockRe.exec(cleaned);
  while (m !== null) {
    if (m.index > last) {
      const between = cleaned.slice(last, m.index).trim();
      if (between) out.push({ kind: 'text', text: between });
    }
    const seg = m[0];
    const lower = seg.toLowerCase();

    if (/^<h([1-6])\b/.test(lower)) {
      const level = Number(lower[2]) || 3;
      const inner = seg
        .replace(/^<h[1-6]\b[^>]*>/i, '')
        .replace(/<\/h[1-6]>$/i, '')
        .trim();
      out.push({ kind: 'heading', level, html: inner });
    } else if (/^<p\b/.test(lower)) {
      const inner = seg
        .replace(/^<p\b[^>]*>/i, '')
        .replace(/<\/p>$/i, '')
        .trim();
      out.push({ kind: 'paragraph', html: inner });
    } else if (lower.startsWith('<hr')) {
      out.push({ kind: 'hr' });
    } else if (lower.startsWith('<footer')) {
      const inner = seg
        .replace(/^<footer\b[^>]*>/i, '')
        .replace(/<\/footer>$/i, '')
        .trim();
      out.push({ kind: 'footer', html: inner });
    } else if (lower.startsWith('<pre')) {
      const langMatch =
        /class=(?:"[^"]*language-([a-z0-9_-]+)[^"]*"|'[^']*language-([a-z0-9_-]+)[^']*')/i.exec(
          seg
        );
      const lang = langMatch ? langMatch[1] || langMatch[2] || '' : '';
      const inner = seg
        .replace(/^<pre\b[^>]*>/i, '')
        .replace(/<\/pre>$/i, '')
        .replace(/^<code\b[^>]*>/i, '')
        .replace(/<\/code>$/i, '');
      out.push({ kind: 'pre', lang, text: unescapeEntities(inner) });
    } else if (lower.startsWith('<blockquote')) {
      const expandable = /expandable/i.test(seg.slice(0, seg.indexOf('>')));
      const inner = seg
        .replace(/^<blockquote\b[^>]*>/i, '')
        .replace(/<\/blockquote>$/i, '')
        .trim();
      out.push({ kind: 'quote', html: inner, expandable });
    } else if (lower.startsWith('<details')) {
      const sumMatch = /<summary\b[^>]*>([\s\S]*?)<\/summary>/i.exec(seg);
      const summary = sumMatch ? sumMatch[1].trim() : '展开详情';
      const inner = seg
        .replace(/^<details\b[^>]*>/i, '')
        .replace(/<\/details>$/i, '')
        .replace(/<summary\b[^>]*>[\s\S]*?<\/summary>/i, '')
        .trim();
      out.push({ kind: 'details', summary, html: inner });
    } else if (lower.startsWith('<table')) {
      const openTag = seg.slice(0, seg.indexOf('>') + 1).toLowerCase();
      const bordered = openTag.includes('bordered') || openTag.includes('border=');
      const striped = openTag.includes('striped');
      const trMatches = [...seg.matchAll(/<tr\b[^>]*>([\s\S]*?)<\/tr>/gi)];
      const rows: ParsedCell[][] = [];
      for (const tr of trMatches) {
        const cellMatches = [...tr[1].matchAll(/<(th|td)\b([^>]*)>([\s\S]*?)<\/\1>/gi)];
        const rowCells: ParsedCell[] = cellMatches.map((c) => {
          const attrs = c[2] || '';
          const csMatch = /colspan=(?:"(\d+)"|'(\d+)'|(\d+))/i.exec(attrs);
          const colSpan = csMatch ? Number(csMatch[1] || csMatch[2] || csMatch[3]) || 1 : 1;
          return {
            isHeader: c[1].toLowerCase() === 'th',
            colSpan,
            html: c[3].trim(),
          };
        });
        if (rowCells.length > 0) rows.push(rowCells);
      }
      out.push({ kind: 'table', bordered, striped, rows });
    } else if (lower.startsWith('<ul') || lower.startsWith('<ol')) {
      const items = [...seg.matchAll(/<li\b[^>]*>([\s\S]*?)<\/li>/gi)].map((x) => x[1].trim());
      out.push({ kind: 'list', ordered: lower.startsWith('<ol'), items });
    } else if (lower.startsWith('<tg-button-row')) {
      const buttons = [...seg.matchAll(/<tg-button\b([^>]*)>([\s\S]*?)<\/tg-button>/gi)].map(
        (b) => {
          const styleMatch = /style=(?:"([^"]*)"|'([^']*)')/i.exec(b[1] || '');
          return {
            text: stripHtmlTags(b[2]).trim(),
            style: (styleMatch ? styleMatch[1] || styleMatch[2] || '' : '').toLowerCase(),
          };
        }
      );
      if (buttons.length > 0) out.push({ kind: 'button_row', buttons });
    }

    last = m.index + seg.length;
    m = blockRe.exec(cleaned);
  }
  if (last < cleaned.length) {
    const tail = cleaned.slice(last).trim();
    if (tail) out.push({ kind: 'text', text: tail });
  }
  return out;
}

function renderPreBlock(lang: string, text: string, key: string): ReactNode {
  const isDiff = lang.toLowerCase() === 'diff';
  const lines = text.split('\n');
  return (
    <div
      key={key}
      className="overflow-x-auto rounded-lg border border-border-subtle/80 bg-slate-100/90 dark:bg-surface-canvas/90 px-2.5 py-2 font-mono text-[11px] leading-[1.55]"
    >
      {lang && (
        <div className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-ink-muted">
          {lang}
        </div>
      )}
      <div className="space-y-0.5">
        {lines.map((line, idx) => {
          if (isDiff && line.startsWith('+')) {
            return (
              <div key={idx} className="whitespace-pre text-emerald-700 dark:text-emerald-400">
                {line}
              </div>
            );
          }
          if (isDiff && line.startsWith('-')) {
            return (
              <div key={idx} className="whitespace-pre text-rose-700 dark:text-rose-400">
                {line}
              </div>
            );
          }
          return (
            <div key={idx} className="whitespace-pre text-ink-secondary">
              {line || '\u00A0'}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function renderBlockList(blocks: PreviewBlock[], isPlain: boolean): ReactNode {
  return blocks.map((blk, bIdx) => {
    if (blk.kind === 'heading') {
      const sizeCls =
        blk.level === 1
          ? 'text-[17px]'
          : blk.level === 2
            ? 'text-[15.5px]'
            : blk.level === 3
              ? 'text-[14.5px]'
              : 'text-[13px]';
      return (
        <div
          key={`h-${bIdx}`}
          className={`${sizeCls} font-bold tracking-tight text-ink-primary leading-snug`}
        >
          {renderInlineHtml(blk.html)}
        </div>
      );
    }
    if (blk.kind === 'paragraph') {
      return (
        <p key={`p-${bIdx}`} className="break-words leading-relaxed">
          {renderInlineHtml(blk.html)}
        </p>
      );
    }
    if (blk.kind === 'hr') {
      return <hr key={`hr-${bIdx}`} className="border-border-subtle" />;
    }
    if (blk.kind === 'footer') {
      return (
        <div key={`f-${bIdx}`} className="pt-0.5 text-[11px] text-ink-muted">
          {renderInlineHtml(blk.html)}
        </div>
      );
    }
    if (blk.kind === 'pre') {
      return renderPreBlock(blk.lang, blk.text, `pre-${bIdx}`);
    }
    if (blk.kind === 'table') {
      return (
        <div
          key={`tb-${bIdx}`}
          className={`overflow-x-auto rounded-lg ${
            blk.bordered ? 'border border-border-subtle' : 'border border-border-subtle/50'
          }`}
        >
          <table className="w-full border-collapse text-[11.5px] leading-snug">
            <tbody>
              {blk.rows.map((row, rIdx) => (
                <tr
                  key={rIdx}
                  className={
                    blk.striped && rIdx % 2 === 0 ? 'bg-slate-900/[0.03] dark:bg-white/[0.03]' : ''
                  }
                >
                  {row.map((cell, cIdx) => {
                    const Tag = cell.isHeader ? 'th' : 'td';
                    const isLabelCol = !cell.isHeader && row.length >= 2 && cIdx % 2 === 0;
                    return (
                      <Tag
                        key={cIdx}
                        colSpan={cell.colSpan}
                        className={`px-2 py-1.5 align-top ${
                          blk.bordered ? 'border-b border-border-subtle/60 last:border-r-0' : ''
                        } ${
                          cell.isHeader
                            ? 'bg-slate-100/80 dark:bg-surface-subtle text-left font-medium text-ink-muted'
                            : isLabelCol
                              ? 'whitespace-nowrap text-ink-muted'
                              : 'text-ink-primary break-words'
                        }`}
                      >
                        {renderInlineHtml(cell.html)}
                      </Tag>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    if (blk.kind === 'details') {
      const innerBlocks = parseBlocks(blk.html);
      return (
        <details
          key={`d-${bIdx}`}
          open
          className="rounded-lg border border-border-subtle/80 bg-slate-50/70 dark:bg-surface-subtle/50 px-2.5 py-1.5 text-[12px]"
        >
          <summary className="cursor-pointer select-none font-medium text-ink-primary">
            {renderInlineHtml(blk.summary)}
          </summary>
          <div className="mt-1.5 space-y-1.5 text-ink-secondary">
            {renderBlockList(innerBlocks, false)}
          </div>
        </details>
      );
    }
    if (blk.kind === 'quote') {
      const innerBlocks = parseBlocks(blk.html);
      return (
        <div
          key={`q-${bIdx}`}
          className="rounded-md border-l-2 border-blue-500/80 bg-blue-500/[0.07] dark:bg-blue-400/[0.08] px-2.5 py-1.5 text-[12px] text-ink-secondary space-y-1"
        >
          {renderBlockList(innerBlocks, false)}
        </div>
      );
    }
    if (blk.kind === 'list') {
      const ListTag = blk.ordered ? 'ol' : 'ul';
      return (
        <ListTag
          key={`l-${bIdx}`}
          className={`${blk.ordered ? 'list-decimal' : 'list-disc'} pl-4 space-y-0.5 text-[12px]`}
        >
          {blk.items.map((item, idx) => (
            <li key={idx} className="break-words">
              {renderInlineHtml(item)}
            </li>
          ))}
        </ListTag>
      );
    }
    if (blk.kind === 'button_row') {
      return (
        <div
          key={`br-${bIdx}`}
          className="grid gap-1.5 pt-0.5"
          style={{
            gridTemplateColumns: `repeat(${Math.min(blk.buttons.length, 4)}, minmax(0, 1fr))`,
          }}
        >
          {blk.buttons.map((btn, idx) => (
            <div
              key={idx}
              className={
                btn.style === 'primary'
                  ? 'rounded-lg bg-blue-600 px-2.5 py-1.5 text-center text-[11.5px] font-medium text-white'
                  : btn.style === 'danger' || btn.style === 'destructive'
                    ? 'rounded-lg bg-rose-600 px-2.5 py-1.5 text-center text-[11.5px] font-medium text-white'
                    : 'rounded-lg border border-border-subtle bg-surface-subtle px-2.5 py-1.5 text-center text-[11.5px] font-medium text-ink-primary'
              }
            >
              {btn.text}
            </div>
          ))}
        </div>
      );
    }
    return (
      <div key={`t-${bIdx}`} className="space-y-0.5">
        {isPlain
          ? blk.text.split('\n').map((line, lIdx) => (
              <div key={lIdx} className="break-words">
                {line || '\u00A0'}
              </div>
            ))
          : blk.text.split('\n').map((line, lIdx) => (
              <div key={lIdx} className="break-words">
                {line ? renderInlineHtml(line) : '\u00A0'}
              </div>
            ))}
      </div>
    );
  });
}

export function TelegramRichPreview({
  htmlText,
  parseMode,
  isEmbyEvent,
  showEmbyButtons,
  posterTitle,
  compact = false,
}: {
  htmlText: string;
  parseMode: TelegramRenderMode;
  isEmbyEvent: boolean;
  showEmbyButtons: boolean;
  posterTitle?: string;
  compact?: boolean;
}) {
  const isPlain = parseMode === 'plain';
  const isRich = parseMode === 'rich';
  const blocks = useMemo<PreviewBlock[]>(() => {
    if (isPlain) {
      return [{ kind: 'text', text: stripHtmlTags(htmlText) }];
    }
    return parseBlocks(htmlText);
  }, [htmlText, isPlain]);

  return (
    <div
      className={`rounded-xl border border-border-subtle bg-[#e7eff7] dark:bg-surface-canvas ${
        compact ? 'p-3' : 'p-3.5 sm:p-4'
      }`}
    >
      <div className="mx-auto max-w-[400px] space-y-1.5">
        <div className="flex items-center gap-2 pb-0.5">
          <span className="inline-flex h-6 w-6 items-center justify-center rounded-full bg-blue-600 text-white shadow-xs">
            <Send className="h-3 w-3" />
          </span>
          <span className="text-xs font-semibold text-ink-primary">StrmFlow Bot</span>
          <span className="rounded bg-blue-500/15 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-sky-300">
            {isRich ? 'RICH' : isPlain ? 'PLAIN' : 'BOT'}
          </span>
        </div>

        <div className="overflow-hidden rounded-2xl rounded-tl-sm border border-border-subtle bg-surface-card shadow-sm">
          {isEmbyEvent && (
            <div className="relative flex items-end justify-between bg-gradient-to-br from-slate-800 via-indigo-900 to-sky-800 px-3.5 py-6 text-white">
              <div className="space-y-0.5 min-w-0">
                <div className="text-[10px] uppercase tracking-wider text-white/70">
                  Emby HD Poster · 16:9
                </div>
                <div className="truncate text-xs font-semibold">
                  {posterTitle || '葬送的芙莉莲'}
                </div>
              </div>
              <Film className="h-8 w-8 text-white/60 shrink-0" />
            </div>
          )}

          <div className="px-3.5 py-2.5 text-[12.5px] leading-relaxed text-ink-secondary space-y-2">
            {blocks.length > 0 ? (
              renderBlockList(blocks, isPlain)
            ) : (
              <div className="text-xs italic text-ink-muted">模板内容为空</div>
            )}
            <div className="flex justify-end pt-0.5 text-[10.5px] text-ink-muted tabular-nums">
              09:46
            </div>
          </div>
        </div>

        {showEmbyButtons && (
          <div className="space-y-1.5">
            <div className="rounded-lg bg-blue-600 px-3 py-1.5 text-center text-[11.5px] font-medium text-white shadow-2xs">
              ▶️ 在 Emby 中播放
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              <div className="rounded-lg border border-border-subtle bg-surface-card/95 px-2 py-1.5 text-center text-[11.5px] font-medium text-ink-primary shadow-2xs">
                🎬 TMDB
              </div>
              <div className="rounded-lg border border-border-subtle bg-surface-card/95 px-2 py-1.5 text-center text-[11.5px] font-medium text-ink-primary shadow-2xs">
                🎞️ IMDb
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
