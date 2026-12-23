import type { FmRenameTemplateToken } from '../../../../types/filemanager';

export interface RenameTemplatePreset {
  id: string;
  label: string;
  tokens: FmRenameTemplateToken[];
}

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

export const RENAME_TEMPLATE_PRESETS: RenameTemplatePreset[] = [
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
