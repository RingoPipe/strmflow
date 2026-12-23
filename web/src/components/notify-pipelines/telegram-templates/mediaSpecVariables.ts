import type { TelegramVariableSpec } from './templateEngine';
import { createVariableSpec as spec } from './variableSpec';

export const MEDIA_SPEC_VARIABLES: TelegramVariableSpec[] = [
  spec(
    '质量胶囊 (HTML)',
    '{{quality_html}}',
    '片源与分辨率组合（如 WEB-DL 1080p / REMUX 2160p）',
    '<code>WEB-DL 1080p</code>',
    '媒体质量与制作组',
    true
  ),
  spec(
    '质量 (文本)',
    '{{quality}}',
    '纯文本片源与分辨率组合（如 WEB-DL 1080p）',
    'WEB-DL 1080p',
    '媒体质量与制作组'
  ),
  spec(
    '制作组 / 字幕组',
    '{{release_group}}',
    '完整保留 & / @ 联合制作组与站点尾标',
    'NC-Raws',
    '媒体质量与制作组'
  ),
  spec(
    '语言 / 字幕',
    '{{language}}',
    '自动识别的字幕/语言标签（如 简繁日内封 / 简日双语，无则省略）',
    '简繁日内封',
    '媒体质量与制作组'
  ),
  spec(
    '片源格式',
    '{{media_source}}',
    '片源类型（REMUX / UHD BluRay / BluRay / WEB-DL）',
    'WEB-DL',
    '媒体质量与制作组'
  ),
  spec(
    '分辨率',
    '{{resolution}}',
    '视频分辨率（2160p / 1080p / 720p）',
    '1080p',
    '媒体质量与制作组'
  ),
  spec(
    '视频编码',
    '{{video_codec}}',
    '视频编码格式（HEVC / AVC / AV1）',
    'HEVC',
    '媒体质量与制作组'
  ),
  spec(
    'HDR 动态范围',
    '{{hdr_range}}',
    '动态范围（DoVi / HDR10+ / HDR10 / HLG）',
    'DoVi',
    '媒体质量与制作组'
  ),
  spec('色深', '{{bit_depth}}', '色彩位深（10bit / 8bit / 12bit）', '10bit', '媒体质量与制作组'),
  spec(
    '音频编码',
    '{{audio_codec}}',
    '音频编码格式（TrueHD Atmos / DTS-HD MA / DDP / FLAC / AAC）',
    'AAC',
    '媒体质量与制作组'
  ),
  spec(
    '画质胶囊 (HTML)',
    '{{video_specs_html}}',
    '纯视频流参数分胶囊（分辨率/视频编码/HDR/色深）',
    '<code>1080p</code> <code>HEVC</code> <code>10bit</code>',
    '媒体质量与制作组',
    true
  ),
  spec(
    '全规格胶囊 (HTML)',
    '{{media_specs_html}}',
    '含片源/画质/音轨的完整分胶囊 HTML',
    '<code>1080p</code> <code>WEB-DL</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code>',
    '媒体质量与制作组',
    true
  ),
];
