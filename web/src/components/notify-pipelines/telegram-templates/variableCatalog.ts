import type { TelegramTemplateEventKey, TelegramVariableSpec } from './templateEngine';

function spec(
  label: string,
  token: string,
  desc: string,
  sample: string,
  group: string,
  rawHtml?: boolean
): TelegramVariableSpec {
  return rawHtml
    ? { label, token, desc, sample, group, rawHtml }
    : { label, token, desc, sample, group };
}

const MEDIA_SPEC_VARIABLES: TelegramVariableSpec[] = [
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

const SYNC_COMMON_VARIABLES: TelegramVariableSpec[] = [
  spec('任务名', '{{task_name}}', '同步任务名称', 'Aniup', '基础信息'),
  spec('事件图标', '{{icon}}', '实时为 ⚡，全量为 📦', '⚡', '基础信息'),
  spec('事件标题', '{{event_label}}', '实时同步 / 同步完成', '实时同步', '基础信息'),
  spec(
    '同步模式',
    '{{mode_cn}}',
    '中文触发模式（实时监听/增量同步/全量同步）',
    '实时监听',
    '基础信息'
  ),
  spec('耗时', '{{duration}}', '格式化执行耗时', '1.8s', '基础信息'),
  spec(
    '统计摘要',
    '{{stats_compact}}',
    '自动省略为 0 的紧凑变更统计',
    '+6 STRM / -2 STRM',
    '统计指标'
  ),
  spec('新增 STRM 数', '{{strm_created}}', '本次新增 STRM 数量', '6', '统计指标'),
  spec('删除 STRM 数', '{{strm_deleted}}', '本次删除 STRM 数量', '2', '统计指标'),
  spec('新增元数据数', '{{meta_downloaded}}', '本次下载字幕/图片/NFO 数量', '4', '统计指标'),
  spec('清理元数据数', '{{meta_deleted}}', '本次清理元数据数量', '0', '统计指标'),
  spec('涉及目录数', '{{folder_count}}', '发生变更的目录数量', '3', '统计指标'),
  spec(
    '多目录后缀',
    '{{folder_count_label}}',
    '目录数 ≥ 2 时为「N 目录」，否则为空',
    '3 目录',
    '统计指标'
  ),
  spec('变更总条数', '{{change_count}}', '变更明细总事件数', '8', '统计指标'),
  spec(
    '首个目录',
    '{{top_folder}}',
    '第一个变更目录名',
    '葬送的芙莉莲 (2023) / Season 4',
    '变更明细'
  ),
  spec('首个文件名', '{{first_item}}', '首条变更文件名', 'S04E05.strm', '变更明细'),
  spec(
    '智能 Diff 明细 (Rich)',
    '{{changes_diff_html}}',
    '单目录内联 Diff 块，多目录自动折叠进单个 <details>',
    '<pre><code class="language-diff">...</code></pre>',
    '变更明细',
    true
  ),
  spec(
    '纯 Diff 文本',
    '{{changes_diff}}',
    '纯文本 Diff，可自包 <pre><code class="language-diff">',
    '📁 葬送的芙莉莲 / Season 4\n+ S04E05.strm',
    '变更明细'
  ),
  spec(
    '表格明细 (Rich)',
    '{{details_rich_table_html}}',
    '按目录分组的变更表格 HTML',
    '<table bordered striped compact>...</table>',
    '变更明细',
    true
  ),
  spec(
    '普通 HTML 明细',
    '{{details_html}}',
    '适用于普通消息的分组明细 HTML',
    '<b>📁 葬送的芙莉莲</b>\n+ S04E05.strm',
    '变更明细',
    true
  ),
  spec(
    '本地时间戳',
    '{{timestamp_html}}',
    'Telegram <tg-time> 自动适配设备时区',
    '2026-12-15 09:46:08',
    '通用字段',
    true
  ),
  spec(
    '纯文本时间',
    '{{timestamp}}',
    'YYYY-MM-DD HH:mm:ss 格式时间',
    '2026-12-15 09:46:08',
    '通用字段'
  ),
  spec(
    'Unix 秒级时间',
    '{{unix_time}}',
    '可用于自定义 <tg-time unix="{{unix_time}}">',
    '1797299168',
    '通用字段'
  ),
  ...MEDIA_SPEC_VARIABLES,
];

export const TELEGRAM_EVENT_VARIABLES: Record<TelegramTemplateEventKey, TelegramVariableSpec[]> = {
  realtime_strm: SYNC_COMMON_VARIABLES,
  sync_task: SYNC_COMMON_VARIABLES,
  emby_event: [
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
  ],
  circuit_breaker: [
    spec('告警标题', '{{title}}', '告警主标题', '删除保护熔断已触发', '告警信息'),
    spec(
      '告警全文',
      '{{content}}',
      '完整告警文本内容',
      '任务：完结动漫\n阈值：待删 312 / 上限 200',
      '告警信息'
    ),
    spec(
      '智能告警表格 (Rich)',
      '{{alert_table_html}}',
      '自动将键值行排版为移动端防挤压双列表 + 处理指引',
      '<table bordered striped compact>...</table>',
      '告警信息',
      true
    ),
    spec('关联任务', '{{task_name}}', '触发告警的任务名', '完结动漫', '结构化字段'),
    spec(
      '阈值详情',
      '{{threshold_summary}}',
      '待删条数与安全上限摘要',
      '待删 312 / 上限 200',
      '结构化字段'
    ),
    spec(
      '当前状态',
      '{{status_text}}',
      '系统处置状态说明',
      '已暂停自动清理，等待人工审批',
      '结构化字段'
    ),
    spec(
      '处理指引',
      '{{action_hint}}',
      '推荐人工操作步骤',
      '请前往 StrmFlow 控制台「安全审批」核对变更清单。',
      '结构化字段'
    ),
    spec(
      '本地时间戳',
      '{{timestamp_html}}',
      'Telegram <tg-time> 自适应时区时间',
      '2026-12-15 09:34:09',
      '通用字段',
      true
    ),
    spec('纯文本时间', '{{timestamp}}', 'YYYY-MM-DD HH:mm:ss', '2026-12-15 09:34:09', '通用字段'),
  ],
};
