import { isSafeHttpUrl } from '../systemSettingsHelpers';

export interface ParsedInlineLink {
  label: string;
  href: string;
  end: number;
}

export type InlineToken =
  | { type: 'text'; value: string }
  | { type: 'code'; value: string }
  | { type: 'strong'; value: string }
  | { type: 'link'; label: string; href: string };

export function parseInlineLink(text: string, start: number): ParsedInlineLink | null {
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
        if (!isSafeHttpUrl(href)) {
          return null;
        }
        return { label, href, end: i + 1 };
      }
      parenDepth -= 1;
    }
  }
  return null;
}

export function parseInlineTokens(text: string): InlineToken[] {
  const tokens: InlineToken[] = [];
  let plainStart = 0;
  let pos = 0;

  const flushPlain = (end: number) => {
    if (end > plainStart) {
      tokens.push({ type: 'text', value: text.slice(plainStart, end) });
    }
  };

  while (pos < text.length) {
    if (text[pos] === '`') {
      const end = text.indexOf('`', pos + 1);
      if (end > pos + 1) {
        flushPlain(pos);
        tokens.push({ type: 'code', value: text.slice(pos + 1, end) });
        pos = end + 1;
        plainStart = pos;
        continue;
      }
    } else if (text.startsWith('**', pos)) {
      const end = text.indexOf('**', pos + 2);
      if (end > pos + 2) {
        flushPlain(pos);
        tokens.push({ type: 'strong', value: text.slice(pos + 2, end) });
        pos = end + 2;
        plainStart = pos;
        continue;
      }
    } else if (text[pos] === '[') {
      const link = parseInlineLink(text, pos);
      if (link) {
        flushPlain(pos);
        tokens.push({ type: 'link', label: link.label, href: link.href });
        pos = link.end;
        plainStart = pos;
        continue;
      }
    }
    pos += 1;
  }

  flushPlain(text.length);
  return tokens;
}
