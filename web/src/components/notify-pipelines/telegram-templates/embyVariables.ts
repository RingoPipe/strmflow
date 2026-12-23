import { MEDIA_SPEC_VARIABLES } from './mediaSpecVariables';
import type { TelegramVariableSpec } from './templateEngine';
import { createVariableSpec as spec } from './variableSpec';

export const EMBY_EVENT_VARIABLES: TelegramVariableSpec[] = [
  spec(
    '可点击标题 (HTML)',
    '{{title_link_html}}',
    '自动绑定 Emby/TMDB 链接的标题 HTML',
    '<a href="...">葬送的芙莉莲 S01 E09-E12</a>',
    '媒体标题',
    true
  ),
  spec(
    '片名+集数',
    '{{header_name}}',
    '完整媒体显示名（电影带年份，剧集带季集）',
    '葬送的芙莉莲 S01 E09-E12',
    '媒体标题'
  ),
  spec('纯片名', '{{title}}', '不含年份与季集的媒体标题', '葬送的芙莉莲', '媒体标题'),
  spec('季集标记', '{{episode_label}}', '剧集季集区间（电影为空）', 'S01 E09-E12', '媒体标题'),
  spec('年份', '{{year}}', '发行年份', '2023', '媒体标题'),
  spec('图标', '{{icon}}', '电影为 🎬，剧集为 📺', '📺', '媒体标题'),
  spec('评分', '{{rating}}', '社区评分（如 8.9/10）', '8.9/10', '元数据'),
  spec('媒体类型', '{{kind_cn}}', '电影 / 剧集', '剧集', '元数据'),
  spec('媒体库名', '{{library_name}}', 'Emby 媒体库名称', '动漫番剧', '元数据'),
  spec('分类路径', '{{category_path}}', '类型 / 媒体库组合', '剧集 / 动漫番剧', '元数据'),
  ...MEDIA_SPEC_VARIABLES,
  spec('TMDB ID', '{{tmdb_id}}', 'TMDB 数字编号', '209867', '外链与标识'),
  spec(
    'TMDB 链接',
    '{{tmdb_url}}',
    '完整 TMDB 详情页 URL',
    'https://www.themoviedb.org/tv/209867',
    '外链与标识'
  ),
  spec('IMDb ID', '{{imdb_id}}', 'IMDb tt 编号', 'tt22248376', '外链与标识'),
  spec(
    'IMDb 链接',
    '{{imdb_url}}',
    '完整 IMDb 详情页 URL',
    'https://www.imdb.com/title/tt22248376/',
    '外链与标识'
  ),
  spec(
    'Emby 播放链接',
    '{{play_url}}',
    '公网 Emby 直达播放 URL',
    'https://emby.example.com/web/index.html#!/item?id=102488',
    '外链与标识'
  ),
  spec(
    '媒体路径',
    '{{item_path}}',
    'Emby 侧媒体文件路径',
    '/media/Anime/葬送的芙莉莲 (2023)/Season 1',
    '正文与封面'
  ),
  spec(
    '剧情简介',
    '{{overview}}',
    '截断后的中文剧情简介',
    '打倒魔王之后，精灵魔法使芙莉莲踏上新的旅途。',
    '正文与封面'
  ),
  spec(
    '内嵌封面 (Rich)',
    '{{poster_html}}',
    'Rich Message 满宽海报 <img> 标签',
    '<img src="tg://photo?id=poster"/>',
    '正文与封面',
    true
  ),
  spec(
    '本地时间戳',
    '{{timestamp_html}}',
    'Telegram <tg-time> 自适应时区时间',
    '2026-12-15 09:40:05',
    '通用字段',
    true
  ),
  spec('纯文本时间', '{{timestamp}}', 'YYYY-MM-DD HH:mm:ss', '2026-12-15 09:40:05', '通用字段'),
];
