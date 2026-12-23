export type MarkdownBlockNode =
  | { type: 'code'; content: string }
  | { type: 'heading'; level: number; content: string }
  | { type: 'ul'; items: string[] }
  | { type: 'ol'; items: string[] }
  | { type: 'paragraph'; content: string };

const HEADING_RE = /^(#{1,4})\s+(.+)$/;
const UNORDERED_ITEM_RE = /^[-*+]\s+/;
const ORDERED_ITEM_RE = /^\d+\.\s+/;

export function parseMarkdownBlocks(markdown: string): MarkdownBlockNode[] {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n');
  const blocks: MarkdownBlockNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const trimmed = lines[i].trim();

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
      blocks.push({ type: 'code', content: codeLines.join('\n') });
      continue;
    }

    const headingMatch = HEADING_RE.exec(trimmed);
    if (headingMatch) {
      blocks.push({
        type: 'heading',
        level: headingMatch[1].length,
        content: headingMatch[2],
      });
      i += 1;
      continue;
    }

    if (UNORDERED_ITEM_RE.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && UNORDERED_ITEM_RE.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(UNORDERED_ITEM_RE, ''));
        i += 1;
      }
      blocks.push({ type: 'ul', items });
      continue;
    }

    if (ORDERED_ITEM_RE.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && ORDERED_ITEM_RE.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(ORDERED_ITEM_RE, ''));
        i += 1;
      }
      blocks.push({ type: 'ol', items });
      continue;
    }

    const paraLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== '' &&
      !lines[i].trim().startsWith('```') &&
      !/^#{1,4}\s+/.test(lines[i].trim()) &&
      !UNORDERED_ITEM_RE.test(lines[i].trim()) &&
      !ORDERED_ITEM_RE.test(lines[i].trim())
    ) {
      paraLines.push(lines[i].trim());
      i += 1;
    }
    blocks.push({ type: 'paragraph', content: paraLines.join(' ') });
  }

  return blocks;
}
