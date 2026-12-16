import type { ReactNode } from 'react';
import { ScrollableRegion } from '../UiPrimitives';

function renderInlineMarkdown(text: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  const tokenRe = /(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\((https?:\/\/[^\s)]+)\))/g;
  let lastIdx = 0;
  let match: RegExpExecArray | null = tokenRe.exec(text);
  let key = 0;

  while (match !== null) {
    if (match.index > lastIdx) {
      nodes.push(text.slice(lastIdx, match.index));
    }
    const token = match[0];
    if (token.startsWith('`') && token.endsWith('`')) {
      nodes.push(
        <code
          key={`c-${key++}`}
          className="rounded bg-slate-200/80 dark:bg-zinc-800 px-1 py-0.5 font-mono text-[11px] text-slate-800 dark:text-zinc-200"
        >
          {token.slice(1, -1)}
        </code>
      );
    } else if (token.startsWith('**') && token.endsWith('**')) {
      nodes.push(
        <strong key={`b-${key++}`} className="font-semibold text-ink-primary">
          {token.slice(2, -2)}
        </strong>
      );
    } else if (token.startsWith('[')) {
      const sep = token.indexOf('](');
      const label = sep > 1 ? token.slice(1, sep) : token;
      const href = match[2];
      nodes.push(
        <a
          key={`a-${key++}`}
          href={href}
          target="_blank"
          rel="noreferrer"
          className="text-ink-info hover:underline"
        >
          {label}
        </a>
      );
    }
    lastIdx = match.index + token.length;
    match = tokenRe.exec(text);
  }

  if (lastIdx < text.length) {
    nodes.push(text.slice(lastIdx));
  }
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

    const paraLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== '' &&
      !lines[i].trim().startsWith('```') &&
      !/^#{1,4}\s+/.test(lines[i].trim()) &&
      !/^[-*+]\s+/.test(lines[i].trim())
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

  return (
    <ScrollableRegion
      label="版本更新说明"
      className="max-h-52 overflow-y-auto rounded bg-slate-50 dark:bg-surface-canvas/60 p-3 space-y-2 break-words"
    >
      {blocks}
    </ScrollableRegion>
  );
}
