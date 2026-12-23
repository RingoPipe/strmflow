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
