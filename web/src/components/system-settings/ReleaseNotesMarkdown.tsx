import type { ReactNode } from 'react';
import { ScrollableRegion } from '../UiPrimitives';

interface ParsedInlineLink {
  label: string;
  href: string;
  end: number;
}

function parseInlineLink(text: string, start: number): ParsedInlineLink | null {
  const closeBracket = text.indexOf(']', start + 1);
  if (closeBracket <= start + 1 || text[closeBracket + 1] !== '(') {
    return null;
  }
  const label = text.slice(start + 1, closeBracket);
  if (label.includes('[')) {
    return null;
  }
  const urlStart = closeBracket + 2;
  const rest = text.slice(urlStart);
  if (!rest.startsWith('http://') && !rest.startsWith('https://')) {
    return null;
  }
  let parenDepth = 0;
  for (let i = urlStart; i < text.length; i += 1) {
    const ch = text[i];
    if (/\s/.test(ch)) {
      return null;
    }
    if (ch === '(') {
      parenDepth += 1;
    } else if (ch === ')') {
      if (parenDepth === 0) {
        const href = text.slice(urlStart, i);
        if (href === 'http://' || href === 'https://') {
          return null;
        }
        return { label, href, end: i + 1 };
      }
      parenDepth -= 1;
    }
  }
  return null;
}

function renderInlineMarkdown(text: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let plainStart = 0;
  let pos = 0;
  let key = 0;

  const flushPlain = (end: number) => {
    if (end > plainStart) {
      nodes.push(text.slice(plainStart, end));
    }
  };

  while (pos < text.length) {
    if (text[pos] === '`') {
      const end = text.indexOf('`', pos + 1);
      if (end > pos + 1) {
        flushPlain(pos);
        nodes.push(
          <code
            key={`c-${key++}`}
            className="rounded bg-slate-200/80 dark:bg-zinc-800 px-1 py-0.5 font-mono text-[11px] text-slate-800 dark:text-zinc-200"
          >
            {text.slice(pos + 1, end)}
          </code>
        );
        pos = end + 1;
        plainStart = pos;
        continue;
      }
    } else if (text.startsWith('**', pos)) {
      const end = text.indexOf('**', pos + 2);
      if (end > pos + 2) {
        flushPlain(pos);
        nodes.push(
          <strong key={`b-${key++}`} className="font-semibold text-ink-primary">
            {text.slice(pos + 2, end)}
          </strong>
        );
        pos = end + 2;
        plainStart = pos;
        continue;
      }
    } else if (text[pos] === '[') {
      const link = parseInlineLink(text, pos);
      if (link) {
        flushPlain(pos);
        nodes.push(
          <a
            key={`a-${key++}`}
            href={link.href}
            target="_blank"
            rel="noreferrer"
            className="text-ink-info hover:underline"
          >
            {link.label}
          </a>
        );
        pos = link.end;
        plainStart = pos;
        continue;
      }
    }
    pos += 1;
  }

  flushPlain(text.length);
  return nodes;
}

export function ReleaseNotesMarkdown({ markdown }: { markdown: string }) {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n');
  const blocks: ReactNode[] = [];
  let i = 0;
  let blockKey = 0;

  while (i < lines.length) {
    const raw = lines[i];
    const trimmed = raw.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    if (trimmed.startsWith('```')) {
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push(
        <ScrollableRegion
          key={`pre-${blockKey++}`}
          as="pre"
          role="group"
          label="版本更新代码块"
          className="overflow-x-auto rounded border border-border-subtle bg-surface-terminal p-2 font-mono text-[11px] text-ink-primary leading-relaxed"
        >
          <code>{codeLines.join('\n')}</code>
        </ScrollableRegion>
      );
      continue;
    }

    const headingMatch = /^(#{1,4})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const content = headingMatch[2];
      blocks.push(
        <div
          key={`h-${blockKey++}`}
          className={`font-semibold text-ink-primary ${
            level <= 2 ? 'text-xs pt-1' : 'text-[11.5px] pt-1'
          }`}
        >
          {renderInlineMarkdown(content)}
        </div>
      );
      i += 1;
      continue;
    }

    if (/^[-*+]\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^[-*+]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^[-*+]\s+/, ''));
        i += 1;
      }
      blocks.push(
        <ul
          key={`ul-${blockKey++}`}
          className="list-disc pl-4 space-y-1 text-[11.5px] leading-relaxed text-ink-secondary"
        >
          {items.map((item, idx) => (
            <li key={idx}>{renderInlineMarkdown(item)}</li>
          ))}
        </ul>
      );
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+\.\s+/, ''));
        i += 1;
      }
      blocks.push(
        <ol
          key={`ol-${blockKey++}`}
          className="list-decimal pl-4 space-y-1 text-[11.5px] leading-relaxed text-ink-secondary"
        >
          {items.map((item, idx) => (
            <li key={idx}>{renderInlineMarkdown(item)}</li>
          ))}
        </ol>
      );
      continue;
    }

    const paraLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== '' &&
      !lines[i].trim().startsWith('```') &&
      !/^#{1,4}\s+/.test(lines[i].trim()) &&
      !/^[-*+]\s+/.test(lines[i].trim()) &&
      !/^\d+\.\s+/.test(lines[i].trim())
    ) {
      paraLines.push(lines[i].trim());
      i += 1;
    }
    blocks.push(
      <p key={`p-${blockKey++}`} className="text-[11.5px] leading-relaxed text-ink-secondary">
        {renderInlineMarkdown(paraLines.join(' '))}
      </p>
    );
  }

  if (blocks.length === 0) {
    return null;
  }

  return (
    <ScrollableRegion
      label="版本更新说明"
      className="max-h-52 overflow-y-auto rounded bg-slate-50 dark:bg-surface-canvas/60 p-3 space-y-2 break-words"
    >
      {blocks}
    </ScrollableRegion>
  );
}
