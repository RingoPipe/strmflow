export interface MiddleSplitResult {
  head: string;
  tail: string;
}

const MULTI_DOT_SUFFIX_RE =
  /(?:\.(?:tar\.(?:gz|bz2|xz|zst)|(?:zh|chs|cht|sc|tc|jpn|eng|en|ja|ko|fr|de|es|ru)(?:[-_][a-zA-Z0-9]+)?\.(?:srt|ass|ssa|vtt|sub|sup|idx)|(?:default|forced|sdh|hi)\.(?:srt|ass|ssa|vtt|sub))|\.[a-zA-Z0-9]{1,8})$/i;

const EPISODE_OR_TAIL_TOKEN_RE =
  /(?:^|([-_\s.[(（【]+))((?:S\d{1,2}E\d{1,4}(?:[-–]E?\d{1,4})?|EP?\d{1,4}|第\d{1,4}[话話集期回]|SP\d{1,2}|OVA\d{0,2}|OAD\d{0,2})(?=$|[-_\s.\])）】/\\])[^/\\]*)$/i;

const MIN_SPLIT_VISUAL_UNITS = 20;
const MIN_HEAD_VISUAL_UNITS = 6;
const MAX_TAIL_VISUAL_UNITS = 28;
const DEFAULT_TAIL_VISUAL_UNITS = 16;

export function charVisualWidth(ch: string): number {
  const code = ch.codePointAt(0) ?? 0;
  if (
    (code >= 0x1100 && code <= 0x115f) ||
    (code >= 0x2e80 && code <= 0x9fff) ||
    (code >= 0xac00 && code <= 0xd7a3) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xfe10 && code <= 0xfe6f) ||
    (code >= 0xff00 && code <= 0xff60) ||
    (code >= 0xffe0 && code <= 0xffe6) ||
    (code >= 0x20000 && code <= 0x3ffff)
  ) {
    return 2;
  }
  return 1;
}

export function measureVisualWidth(text: string): number {
  if (!text) {
    return 0;
  }
  let width = 0;
  for (const ch of text) {
    width += charVisualWidth(ch);
  }
  return width;
}

function takeRightByVisualWidth(text: string, maxUnits: number): string {
  const chars = Array.from(text);
  let used = 0;
  let startIdx = chars.length;
  for (let i = chars.length - 1; i >= 0; i -= 1) {
    const w = charVisualWidth(chars[i]);
    if (used + w > maxUnits) {
      break;
    }
    used += w;
    startIdx = i;
  }
  return chars.slice(startIdx).join('');
}

function takeLeftByVisualWidth(text: string, maxUnits: number): string {
  const chars = Array.from(text);
  let used = 0;
  let endIdx = 0;
  for (let i = 0; i < chars.length; i += 1) {
    const w = charVisualWidth(chars[i]);
    if (used + w > maxUnits) {
      break;
    }
    used += w;
    endIdx = i + 1;
  }
  return chars.slice(0, endIdx).join('');
}

function extractPreservedTail(value: string, maxTailUnits: number): string {
  const lastSep = Math.max(value.lastIndexOf('/'), value.lastIndexOf('\\'));
  const leaf = lastSep >= 0 ? value.slice(lastSep + 1) : value;

  if (!leaf) {
    return takeRightByVisualWidth(value, Math.min(DEFAULT_TAIL_VISUAL_UNITS, maxTailUnits));
  }

  const extMatch = MULTI_DOT_SUFFIX_RE.exec(leaf);
  const ext = extMatch ? extMatch[0] : '';
  const stem = ext ? leaf.slice(0, leaf.length - ext.length) : leaf;

  const epMatch = EPISODE_OR_TAIL_TOKEN_RE.exec(stem);
  if (epMatch) {
    const candidate = `${epMatch[0]}${ext}`;
    if (measureVisualWidth(candidate) <= maxTailUnits) {
      return candidate;
    }
    const trimmedCandidate = `${epMatch[0].replace(/^[-_\s.]+/, '')}${ext}`;
    if (measureVisualWidth(trimmedCandidate) <= maxTailUnits) {
      return trimmedCandidate;
    }
  }

  if (measureVisualWidth(leaf) <= maxTailUnits) {
    return leaf;
  }

  if (ext) {
    const extUnits = measureVisualWidth(ext);
    if (extUnits <= maxTailUnits) {
      const tailBudget = Math.min(DEFAULT_TAIL_VISUAL_UNITS, maxTailUnits);
      const stemBudget = Math.max(0, tailBudget - extUnits);
      const tailStem = stemBudget > 0 ? takeRightByVisualWidth(stem, stemBudget) : '';
      return `${tailStem}${ext}`;
    }
  }

  return takeRightByVisualWidth(leaf, Math.min(DEFAULT_TAIL_VISUAL_UNITS, maxTailUnits));
}

export function splitMiddlePath(value: string): MiddleSplitResult {
  if (!value) {
    return { head: '', tail: '' };
  }

  const totalUnits = measureVisualWidth(value);
  if (totalUnits <= MIN_SPLIT_VISUAL_UNITS) {
    return { head: value, tail: '' };
  }

  const maxTailUnits = Math.min(MAX_TAIL_VISUAL_UNITS, totalUnits - MIN_HEAD_VISUAL_UNITS);
  if (maxTailUnits < 6) {
    return { head: value, tail: '' };
  }

  const tail = extractPreservedTail(value, maxTailUnits);
  if (!tail || tail.length >= value.length) {
    return { head: value, tail: '' };
  }

  const head = value.slice(0, value.length - tail.length);
  if (measureVisualWidth(head) < MIN_HEAD_VISUAL_UNITS) {
    return { head: value, tail: '' };
  }

  return { head, tail };
}

export function truncatePathMiddle(value: string, maxUnits: number): string {
  if (!value || !Number.isFinite(maxUnits) || maxUnits <= 0) {
    return value;
  }

  if (measureVisualWidth(value) <= maxUnits) {
    return value;
  }

  if (maxUnits <= 3) {
    return '…';
  }

  const ellipsisUnits = 1;
  const available = maxUnits - ellipsisUnits;
  const maxTailUnits = Math.max(1, Math.min(MAX_TAIL_VISUAL_UNITS, Math.floor(available * 0.55)));
  let tail = extractPreservedTail(value, maxTailUnits);
  if (measureVisualWidth(tail) > available - 1) {
    tail = takeRightByVisualWidth(value, Math.max(1, available - 1));
  }
  const tailUnits = measureVisualWidth(tail);
  const headBudget = Math.max(1, available - tailUnits);
  const head = takeLeftByVisualWidth(value.slice(0, value.length - tail.length), headBudget);

  return `${head}…${tail}`;
}
