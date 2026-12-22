import type { FmRenameTemplateToken } from '../../../types/filemanager';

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

type IntlWithSegmenter = typeof Intl & {
  Segmenter?: GraphemeSegmenterConstructor;
};

let cachedSegmenterCtor: GraphemeSegmenterConstructor | undefined;
let cachedSegmenter: GraphemeSegmenter | null = null;

function segmentGraphemes(text: string): string[] {
  const SegmenterCtor =
    typeof Intl !== 'undefined' ? (Intl as IntlWithSegmenter).Segmenter : undefined;
  if (typeof SegmenterCtor === 'function') {
    if (cachedSegmenterCtor !== SegmenterCtor || cachedSegmenter === null) {
      cachedSegmenterCtor = SegmenterCtor;
      cachedSegmenter = new SegmenterCtor(undefined, { granularity: 'grapheme' });
    }
    const graphemes: string[] = [];
    for (const { segment } of cachedSegmenter.segment(text)) {
      graphemes.push(segment);
    }
    return graphemes;
  }
  return Array.from(text);
}

function splitSharedExtension(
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

export interface RenameFieldMeta {
  key: string;
  label: string;
  placeholder: string;
  defaultPrefix?: string;
  defaultSuffix?: string;
  defaultOptional?: boolean;
  overridable?: boolean;
}

export const RENAME_TEMPLATE_FIELDS: RenameFieldMeta[] = [
  { key: 'title', label: '标题', placeholder: '留空自动识别，如：葬送的芙莉莲', overridable: true },
  {
    key: 'year',
    label: '年份',
    placeholder: '留空自动识别，如：2023',
    defaultPrefix: ' (',
    defaultSuffix: ')',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'season_episode',
    label: '季集号',
    placeholder: '留空自动识别 S01E01',
    defaultPrefix: ' - ',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'season',
    label: '季号',
    placeholder: '如：01',
    defaultPrefix: 'S',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'episode',
    label: '集数',
    placeholder: '如：05',
    defaultPrefix: 'E',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'resolution',
    label: '分辨率',
    placeholder: '如：1080p / 2160p',
    defaultPrefix: ' - ',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'video_codec',
    label: '视频编码',
    placeholder: '如：HEVC / AV1',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'audio_codec',
    label: '音频编码',
    placeholder: '如：FLAC / Atmos',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'source',
    label: '片源',
    placeholder: '如：WEB-DL / BDRip',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'subtitle_tag',
    label: '字幕标签',
    placeholder: '如：简繁日内封',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'custom',
    label: '自定义占位符',
    placeholder: '手动补充信息，如：收藏版 / 修正版',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'release_group',
    label: '制作组',
    placeholder: '如：LoliHouse / ANi',
    defaultPrefix: '.',
    defaultOptional: true,
    overridable: true,
  },
  {
    key: 'index',
    label: '序号',
    placeholder: '自动递增',
    defaultPrefix: ' - ',
    overridable: false,
  },
  { key: 'stem', label: '原文件名', placeholder: '自动保留原文件名', overridable: false },
  { key: 'ext', label: '文件扩展名', placeholder: '留空保留原扩展名，如 .mkv', overridable: true },
];

export const DEFAULT_TEMPLATE_TOKENS: FmRenameTemplateToken[] = [
  { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
  { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
  { kind: 'field', value: 'season_episode', prefix: ' - ', suffix: '', optional: true },
  { kind: 'field', value: 'resolution', prefix: ' - ', suffix: '', optional: true },
  { kind: 'field', value: 'video_codec', prefix: '.', suffix: '', optional: true },
  { kind: 'field', value: 'audio_codec', prefix: '.', suffix: '', optional: true },
  { kind: 'field', value: 'custom', prefix: '.', suffix: '', optional: true },
  { kind: 'field', value: 'release_group', prefix: '.', suffix: '', optional: true },
  { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
];

export const RENAME_TEMPLATE_PRESETS: Array<{
  id: string;
  label: string;
  tokens: FmRenameTemplateToken[];
}> = [
  {
    id: 'tv-standard',
    label: '剧集标准',
    tokens: DEFAULT_TEMPLATE_TOKENS,
  },
  {
    id: 'movie-standard',
    label: '电影标准',
    tokens: [
      { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
      { kind: 'field', value: 'year', prefix: ' (', suffix: ')', optional: true },
      { kind: 'field', value: 'resolution', prefix: ' - ', suffix: '', optional: true },
      { kind: 'field', value: 'video_codec', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'audio_codec', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'custom', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'release_group', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
    ],
  },
  {
    id: 'anime-clean',
    label: '番剧简洁',
    tokens: [
      { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
      { kind: 'field', value: 'season_episode', prefix: ' - ', suffix: '', optional: true },
      { kind: 'field', value: 'resolution', prefix: ' [', suffix: ']', optional: true },
      { kind: 'field', value: 'subtitle_tag', prefix: '[', suffix: ']', optional: true },
      { kind: 'field', value: 'release_group', prefix: '[', suffix: ']', optional: true },
      { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
    ],
  },
  {
    id: 'keep-stem-append',
    label: '原名补标签',
    tokens: [
      { kind: 'field', value: 'stem', prefix: '', suffix: '', optional: false },
      { kind: 'field', value: 'resolution', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'video_codec', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'custom', prefix: '.', suffix: '', optional: true },
      { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
    ],
  },
];
