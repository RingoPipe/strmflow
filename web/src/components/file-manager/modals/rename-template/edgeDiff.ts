export interface EdgeDiffParts {
  prefix: string;
  oldMid: string;
  newMid: string;
  suffix: string;
}

const DIFF_BOUNDARY_DELIMITERS = new Set([
  '.',
  '-',
  '_',
  ' ',
  '\u3000',
  '[',
  '(',
  '（',
  '【',
  '「',
  '『',
  '《',
  '〈',
]);

interface GraphemeSegmenter {
  segment(input: string): Iterable<{ segment: string }>;
}

type GraphemeSegmenterConstructor = new (
  locales?: string | string[],
  options?: { granularity?: 'grapheme' | 'word' | 'sentence' }
) => GraphemeSegmenter;

function isSegmenterConstructor(value: unknown): value is GraphemeSegmenterConstructor {
  return typeof value === 'function';
}

let cachedSegmenterCtor: GraphemeSegmenterConstructor | undefined;
let cachedSegmenter: GraphemeSegmenter | null = null;

export function segmentGraphemes(text: string): string[] {
  const maybeSegmenter: unknown =
    typeof Intl !== 'undefined' ? Reflect.get(Intl, 'Segmenter') : undefined;
  if (isSegmenterConstructor(maybeSegmenter)) {
    if (cachedSegmenterCtor !== maybeSegmenter || cachedSegmenter === null) {
      cachedSegmenterCtor = maybeSegmenter;
      cachedSegmenter = new maybeSegmenter(undefined, { granularity: 'grapheme' });
    }
    const graphemes: string[] = [];
    for (const { segment } of cachedSegmenter.segment(text)) {
      graphemes.push(segment);
    }
    return graphemes;
  }
  return Array.from(text);
}

export function splitSharedExtension(
  oldText: string,
  newText: string
): { oldStem: string; newStem: string; sharedExt: string } {
  const oldSlash = Math.max(oldText.lastIndexOf('/'), oldText.lastIndexOf('\\'));
  const newSlash = Math.max(newText.lastIndexOf('/'), newText.lastIndexOf('\\'));
  const oldDot = oldText.lastIndexOf('.');
  const newDot = newText.lastIndexOf('.');

  if (oldDot > oldSlash + 1 && newDot > newSlash + 1) {
    const oldExt = oldText.slice(oldDot);
    const newExt = newText.slice(newDot);
    if (oldExt === newExt && oldExt.length > 1 && !/[\\/\s]/.test(oldExt)) {
      return {
        oldStem: oldText.slice(0, oldDot),
        newStem: newText.slice(0, newDot),
        sharedExt: oldExt,
      };
    }
  }

  return { oldStem: oldText, newStem: newText, sharedExt: '' };
}

export function computeEdgeDiff(oldText: string, newText: string): EdgeDiffParts {
  if (oldText === newText) {
    return { prefix: oldText, oldMid: '', newMid: '', suffix: '' };
  }
  const { oldStem, newStem, sharedExt } = splitSharedExtension(oldText, newText);
  const oldChars = segmentGraphemes(oldStem);
  const newChars = segmentGraphemes(newStem);
  let prefixLen = 0;
  const minLen = Math.min(oldChars.length, newChars.length);
  while (prefixLen < minLen && oldChars[prefixLen] === newChars[prefixLen]) {
    prefixLen += 1;
  }

  let suffixLen = 0;
  while (
    suffixLen < minLen - prefixLen &&
    oldChars[oldChars.length - 1 - suffixLen] === newChars[newChars.length - 1 - suffixLen]
  ) {
    suffixLen += 1;
  }

  const oldMidLen = oldChars.length - prefixLen - suffixLen;
  const newMidLen = newChars.length - prefixLen - suffixLen;
  if (oldMidLen === 0 && newMidLen > 0) {
    while (
      prefixLen > 0 &&
      oldChars[prefixLen - 1] === newChars[newChars.length - suffixLen - 1] &&
      DIFF_BOUNDARY_DELIMITERS.has(oldChars[prefixLen - 1])
    ) {
      prefixLen -= 1;
      suffixLen += 1;
    }
  } else if (newMidLen === 0 && oldMidLen > 0) {
    while (
      prefixLen > 0 &&
      newChars[prefixLen - 1] === oldChars[oldChars.length - suffixLen - 1] &&
      DIFF_BOUNDARY_DELIMITERS.has(newChars[prefixLen - 1])
    ) {
      prefixLen -= 1;
      suffixLen += 1;
    }
  }

  const stemSuffix = suffixLen > 0 ? oldChars.slice(oldChars.length - suffixLen).join('') : '';

  return {
    prefix: oldChars.slice(0, prefixLen).join(''),
    oldMid: oldChars.slice(prefixLen, oldChars.length - suffixLen).join(''),
    newMid: newChars.slice(prefixLen, newChars.length - suffixLen).join(''),
    suffix: `${stemSuffix}${sharedExt}`,
  };
}
