export type TelegramTemplateEventKey =
  'realtime_strm' | 'sync_task' | 'emby_event' | 'circuit_breaker';

export type TelegramRenderMode = 'rich' | 'standard';

export interface TelegramVariableSpec {
  label: string;
  token: string;
  desc: string;
  sample: string;
  group: string;
  rawHtml?: boolean;
}

export interface TelegramScenarioSpec {
  key: string;
  label: string;
  sampleVars: Record<string, string>;
  hasPoster?: boolean;
  hasButtons?: boolean;
}

export const TELEGRAM_PARSE_MODES: Array<{
  value: TelegramRenderMode;
  label: string;
  shortLabel: string;
  hint: string;
}> = [
  {
    value: 'rich',
    label: 'Rich 富文本（推荐）',
    shortLabel: 'Rich 富文本',
    hint: 'Bot API 10.1+ 富卡片：支持紧凑表格、折叠明细、Diff 高亮、满宽画报与 32K 长文；旧端自动降级为普通 HTML',
  },
  {
    value: 'standard',
    label: '普通消息（HTML）',
    shortLabel: '普通消息',
    hint: '传统 Telegram HTML 排版：支持加粗、代码块、折叠引用与本地时间戳，兼容全版本客户端',
  },
];

export function normalizeTelegramParseMode(raw?: string): TelegramRenderMode {
  const lower = (raw || 'rich').trim().toLowerCase();
  if (
    lower === 'rich' ||
    lower === 'rich_html' ||
    lower === 'rich-html' ||
    lower === 'rich_markdown' ||
    lower === 'rich-markdown'
  ) {
    return 'rich';
  }
  return 'standard';
}

export const TELEGRAM_TEMPLATE_PRESETS = [
  {
    id: 'compact',
    name: '精简卡片（推荐）',
    desc: '窄屏适配双列紧凑表、突出媒体库与规格徽章、多目录自动折叠 Diff',
  },
  {
    id: 'detailed',
    name: '完整详情',
    desc: '补充媒体路径等扩展明细，展示最多 12 个同步变更目录',
  },
  {
    id: 'minimal',
    name: '极简速报',
    desc: '单行高密速报，适合多任务频道低干扰推送',
  },
  {
    id: 'emby_card',
    name: '影院画报风',
    desc: '强化 Emby 满宽封面、双列媒体库/规格表与 2 行金字塔播放按钮',
  },
] as const;

export const TELEGRAM_TEMPLATE_EVENTS: Array<{
  key: TelegramTemplateEventKey;
  label: string;
  subtitle: string;
}> = [
  { key: 'realtime_strm', label: '实时同步', subtitle: '增量监听变更播报' },
  { key: 'sync_task', label: '全量任务', subtitle: '全量/定时任务汇总' },
  { key: 'emby_event', label: 'Emby 入库', subtitle: '新剧集/电影入库卡片' },
  { key: 'circuit_breaker', label: '异常与拦截告警', subtitle: '删除保护熔断与异常告警' },
];

const MEDIA_SPEC_VARIABLES: TelegramVariableSpec[] = [
  {
    label: '质量胶囊 (HTML)',
    token: '{{quality_html}}',
    desc: '片源与分辨率组合（如 WEB-DL 1080p / REMUX 2160p）',
    sample: '<code>WEB-DL 1080p</code>',
    group: '媒体质量与制作组',
    rawHtml: true,
  },
  {
    label: '质量 (文本)',
    token: '{{quality}}',
    desc: '纯文本片源与分辨率组合（如 WEB-DL 1080p）',
    sample: 'WEB-DL 1080p',
    group: '媒体质量与制作组',
  },
  {
    label: '制作组 / 字幕组',
    token: '{{release_group}}',
    desc: '完整保留 & / @ 联合制作组与站点尾标',
    sample: 'NC-Raws',
    group: '媒体质量与制作组',
  },
  {
    label: '语言 / 字幕',
    token: '{{language}}',
    desc: '自动识别的字幕/语言标签（如 简繁日内封 / 简日双语，无则省略）',
    sample: '简繁日内封',
    group: '媒体质量与制作组',
  },
  {
    label: '片源格式',
    token: '{{media_source}}',
    desc: '片源类型（REMUX / UHD BluRay / BluRay / WEB-DL）',
    sample: 'WEB-DL',
    group: '媒体质量与制作组',
  },
  {
    label: '分辨率',
    token: '{{resolution}}',
    desc: '视频分辨率（2160p / 1080p / 720p）',
    sample: '1080p',
    group: '媒体质量与制作组',
  },
  {
    label: '视频编码',
    token: '{{video_codec}}',
    desc: '视频编码格式（HEVC / AVC / AV1）',
    sample: 'HEVC',
    group: '媒体质量与制作组',
  },
  {
    label: 'HDR 动态范围',
    token: '{{hdr_range}}',
    desc: '动态范围（DoVi / HDR10+ / HDR10 / HLG）',
    sample: 'DoVi',
    group: '媒体质量与制作组',
  },
  {
    label: '色深',
    token: '{{bit_depth}}',
    desc: '色彩位深（10bit / 8bit / 12bit）',
    sample: '10bit',
    group: '媒体质量与制作组',
  },
  {
    label: '音频编码',
    token: '{{audio_codec}}',
    desc: '音频编码格式（TrueHD Atmos / DTS-HD MA / DDP / FLAC / AAC）',
    sample: 'AAC',
    group: '媒体质量与制作组',
  },
  {
    label: '画质胶囊 (HTML)',
    token: '{{video_specs_html}}',
    desc: '纯视频流参数分胶囊（分辨率/视频编码/HDR/色深）',
    sample: '<code>1080p</code> <code>HEVC</code> <code>10bit</code>',
    group: '媒体质量与制作组',
    rawHtml: true,
  },
  {
    label: '全规格胶囊 (HTML)',
    token: '{{media_specs_html}}',
    desc: '含片源/画质/音轨的完整分胶囊 HTML',
    sample:
      '<code>1080p</code> <code>WEB-DL</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code>',
    group: '媒体质量与制作组',
    rawHtml: true,
  },
];

const SYNC_COMMON_VARIABLES: TelegramVariableSpec[] = [
  {
    label: '任务名',
    token: '{{task_name}}',
    desc: '同步任务名称',
    sample: 'Aniup',
    group: '基础信息',
  },
  {
    label: '事件图标',
    token: '{{icon}}',
    desc: '实时为 ⚡，全量为 📦',
    sample: '⚡',
    group: '基础信息',
  },
  {
    label: '事件标题',
    token: '{{event_label}}',
    desc: '实时同步 / 同步完成',
    sample: '实时同步',
    group: '基础信息',
  },
  {
    label: '同步模式',
    token: '{{mode_cn}}',
    desc: '中文触发模式（实时监听/增量同步/全量同步）',
    sample: '实时监听',
    group: '基础信息',
  },
  {
    label: '耗时',
    token: '{{duration}}',
    desc: '格式化执行耗时',
    sample: '1.8s',
    group: '基础信息',
  },
  {
    label: '统计摘要',
    token: '{{stats_compact}}',
    desc: '自动省略为 0 的紧凑变更统计',
    sample: '+6 STRM / -2 STRM',
    group: '统计指标',
  },
  {
    label: '新增 STRM 数',
    token: '{{strm_created}}',
    desc: '本次新增 STRM 数量',
    sample: '6',
    group: '统计指标',
  },
  {
    label: '删除 STRM 数',
    token: '{{strm_deleted}}',
    desc: '本次删除 STRM 数量',
    sample: '2',
    group: '统计指标',
  },
  {
    label: '新增元数据数',
    token: '{{meta_downloaded}}',
    desc: '本次下载字幕/图片/NFO 数量',
    sample: '4',
    group: '统计指标',
  },
  {
    label: '清理元数据数',
    token: '{{meta_deleted}}',
    desc: '本次清理元数据数量',
    sample: '0',
    group: '统计指标',
  },
  {
    label: '涉及目录数',
    token: '{{folder_count}}',
    desc: '发生变更的目录数量',
    sample: '3',
    group: '统计指标',
  },
  {
    label: '多目录后缀',
    token: '{{folder_count_label}}',
    desc: '目录数 ≥ 2 时为「N 目录」，否则为空',
    sample: '3 目录',
    group: '统计指标',
  },
  {
    label: '变更总条数',
    token: '{{change_count}}',
    desc: '变更明细总事件数',
    sample: '8',
    group: '统计指标',
  },
  {
    label: '首个目录',
    token: '{{top_folder}}',
    desc: '第一个变更目录名',
    sample: '葬送的芙莉莲 (2023) / Season 4',
    group: '变更明细',
  },
  {
    label: '首个文件名',
    token: '{{first_item}}',
    desc: '首条变更文件名',
    sample: 'S04E05.strm',
    group: '变更明细',
  },
  {
    label: '智能 Diff 明细 (Rich)',
    token: '{{changes_diff_html}}',
    desc: '单目录内联 Diff 块，多目录自动折叠进单个 <details>',
    sample: '<pre><code class="language-diff">...</code></pre>',
    group: '变更明细',
    rawHtml: true,
  },
  {
    label: '纯 Diff 文本',
    token: '{{changes_diff}}',
    desc: '纯文本 Diff，可自包 <pre><code class="language-diff">',
    sample: '📁 葬送的芙莉莲 / Season 4\n+ S04E05.strm',
    group: '变更明细',
  },
  {
    label: '表格明细 (Rich)',
    token: '{{details_rich_table_html}}',
    desc: '按目录分组的变更表格 HTML',
    sample: '<table bordered striped compact>...</table>',
    group: '变更明细',
    rawHtml: true,
  },
  {
    label: '普通 HTML 明细',
    token: '{{details_html}}',
    desc: '适用于普通消息的分组明细 HTML',
    sample: '<b>📁 葬送的芙莉莲</b>\n+ S04E05.strm',
    group: '变更明细',
    rawHtml: true,
  },
  {
    label: '本地时间戳',
    token: '{{timestamp_html}}',
    desc: 'Telegram <tg-time> 自动适配设备时区',
    sample: '2026-12-15 09:46:08',
    group: '通用字段',
    rawHtml: true,
  },
  {
    label: '纯文本时间',
    token: '{{timestamp}}',
    desc: 'YYYY-MM-DD HH:mm:ss 格式时间',
    sample: '2026-12-15 09:46:08',
    group: '通用字段',
  },
  {
    label: 'Unix 秒级时间',
    token: '{{unix_time}}',
    desc: '可用于自定义 <tg-time unix="{{unix_time}}">',
    sample: '1797299168',
    group: '通用字段',
  },
  ...MEDIA_SPEC_VARIABLES,
];

export const TELEGRAM_EVENT_VARIABLES: Record<TelegramTemplateEventKey, TelegramVariableSpec[]> = {
  realtime_strm: SYNC_COMMON_VARIABLES,
  sync_task: SYNC_COMMON_VARIABLES,
  emby_event: [
    {
      label: '可点击标题 (HTML)',
      token: '{{title_link_html}}',
      desc: '自动绑定 Emby/TMDB 链接的标题 HTML',
      sample: '<a href="...">葬送的芙莉莲 S01 E09-E12</a>',
      group: '媒体标题',
      rawHtml: true,
    },
    {
      label: '片名+集数',
      token: '{{header_name}}',
      desc: '完整媒体显示名（电影带年份，剧集带季集）',
      sample: '葬送的芙莉莲 S01 E09-E12',
      group: '媒体标题',
    },
    {
      label: '纯片名',
      token: '{{title}}',
      desc: '不含年份与季集的媒体标题',
      sample: '葬送的芙莉莲',
      group: '媒体标题',
    },
    {
      label: '季集标记',
      token: '{{episode_label}}',
      desc: '剧集季集区间（电影为空）',
      sample: 'S01 E09-E12',
      group: '媒体标题',
    },
    {
      label: '年份',
      token: '{{year}}',
      desc: '发行年份',
      sample: '2023',
      group: '媒体标题',
    },
    {
      label: '图标',
      token: '{{icon}}',
      desc: '电影为 🎬，剧集为 📺',
      sample: '📺',
      group: '媒体标题',
    },
    {
      label: '评分',
      token: '{{rating}}',
      desc: '社区评分（如 8.9/10）',
      sample: '8.9/10',
      group: '元数据',
    },
    {
      label: '媒体类型',
      token: '{{kind_cn}}',
      desc: '电影 / 剧集',
      sample: '剧集',
      group: '元数据',
    },
    {
      label: '媒体库名',
      token: '{{library_name}}',
      desc: 'Emby 媒体库名称',
      sample: '动漫番剧',
      group: '元数据',
    },
    {
      label: '分类路径',
      token: '{{category_path}}',
      desc: '类型 / 媒体库组合',
      sample: '剧集 / 动漫番剧',
      group: '元数据',
    },
    ...MEDIA_SPEC_VARIABLES,
    {
      label: 'TMDB ID',
      token: '{{tmdb_id}}',
      desc: 'TMDB 数字编号',
      sample: '209867',
      group: '外链与标识',
    },
    {
      label: 'TMDB 链接',
      token: '{{tmdb_url}}',
      desc: '完整 TMDB 详情页 URL',
      sample: 'https://www.themoviedb.org/tv/209867',
      group: '外链与标识',
    },
    {
      label: 'IMDb ID',
      token: '{{imdb_id}}',
      desc: 'IMDb tt 编号',
      sample: 'tt22248376',
      group: '外链与标识',
    },
    {
      label: 'IMDb 链接',
      token: '{{imdb_url}}',
      desc: '完整 IMDb 详情页 URL',
      sample: 'https://www.imdb.com/title/tt22248376/',
      group: '外链与标识',
    },
    {
      label: 'Emby 播放链接',
      token: '{{play_url}}',
      desc: '公网 Emby 直达播放 URL',
      sample: 'https://emby.example.com/web/index.html#!/item?id=102488',
      group: '外链与标识',
    },
    {
      label: '媒体路径',
      token: '{{item_path}}',
      desc: 'Emby 侧媒体文件路径',
      sample: '/media/Anime/葬送的芙莉莲 (2023)/Season 1',
      group: '正文与封面',
    },
    {
      label: '剧情简介',
      token: '{{overview}}',
      desc: '截断后的中文剧情简介',
      sample: '打倒魔王之后，精灵魔法使芙莉莲踏上新的旅途。',
      group: '正文与封面',
    },
    {
      label: '内嵌封面 (Rich)',
      token: '{{poster_html}}',
      desc: 'Rich Message 满宽海报 <img> 标签',
      sample: '<img src="tg://photo?id=poster"/>',
      group: '正文与封面',
      rawHtml: true,
    },
    {
      label: '本地时间戳',
      token: '{{timestamp_html}}',
      desc: 'Telegram <tg-time> 自适应时区时间',
      sample: '2026-12-15 09:40:05',
      group: '通用字段',
      rawHtml: true,
    },
    {
      label: '纯文本时间',
      token: '{{timestamp}}',
      desc: 'YYYY-MM-DD HH:mm:ss',
      sample: '2026-12-15 09:40:05',
      group: '通用字段',
    },
  ],
  circuit_breaker: [
    {
      label: '告警标题',
      token: '{{title}}',
      desc: '告警主标题',
      sample: '删除保护熔断已触发',
      group: '告警信息',
    },
    {
      label: '告警全文',
      token: '{{content}}',
      desc: '完整告警文本内容',
      sample: '任务：完结动漫\n阈值：待删 312 / 上限 200',
      group: '告警信息',
    },
    {
      label: '智能告警表格 (Rich)',
      token: '{{alert_table_html}}',
      desc: '自动将键值行排版为移动端防挤压双列表 + 处理指引',
      sample: '<table bordered striped compact>...</table>',
      group: '告警信息',
      rawHtml: true,
    },
    {
      label: '关联任务',
      token: '{{task_name}}',
      desc: '触发告警的任务名',
      sample: '完结动漫',
      group: '结构化字段',
    },
    {
      label: '阈值详情',
      token: '{{threshold_summary}}',
      desc: '待删条数与安全上限摘要',
      sample: '待删 312 / 上限 200',
      group: '结构化字段',
    },
    {
      label: '当前状态',
      token: '{{status_text}}',
      desc: '系统处置状态说明',
      sample: '已暂停自动清理，等待人工审批',
      group: '结构化字段',
    },
    {
      label: '处理指引',
      token: '{{action_hint}}',
      desc: '推荐人工操作步骤',
      sample: '请前往 StrmFlow 控制台「安全审批」核对变更清单。',
      group: '结构化字段',
    },
    {
      label: '本地时间戳',
      token: '{{timestamp_html}}',
      desc: 'Telegram <tg-time> 自适应时区时间',
      sample: '2026-12-15 09:34:09',
      group: '通用字段',
      rawHtml: true,
    },
    {
      label: '纯文本时间',
      token: '{{timestamp}}',
      desc: 'YYYY-MM-DD HH:mm:ss',
      sample: '2026-12-15 09:34:09',
      group: '通用字段',
    },
  ],
};

export const TELEGRAM_EVENT_SCENARIOS: Record<TelegramTemplateEventKey, TelegramScenarioSpec[]> = {
  realtime_strm: [
    {
      key: 'single',
      label: '单目录',
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '⚡',
        event_label: '实时同步',
        task_name: 'Aniup',
        mode: 'RealtimeWebhook',
        mode_cn: '实时监听',
        trigger_source: '实时监听',
        duration: '12ms',
        stats_compact: '+2 STRM / 元数据 +1',
        stats_summary: '+2 STRM / 元数据 +1',
        strm_created: '2',
        strm_added: '2',
        strm_deleted: '0',
        meta_downloaded: '1',
        meta_added: '1',
        meta_deleted: '0',
        folder_count: '1',
        folder_count_label: '',
        change_count: '2',
        top_folder: '葬送的芙莉莲 (2023) / Season 4',
        first_item: 'S04E05.strm',
        quality: 'WEB-DL 1080p',
        quality_html: '<code>WEB-DL 1080p</code>',
        resolution: '1080p',
        media_source: 'WEB-DL',
        video_codec: 'HEVC',
        hdr_range: '',
        bit_depth: '10bit',
        audio_codec: 'AAC',
        release_group: 'NC-Raws',
        language: '简繁日内封',
        video_specs: '1080p HEVC 10bit',
        video_specs_html: '<code>1080p</code> <code>HEVC</code> <code>10bit</code>',
        media_specs: '1080p WEB-DL HEVC 10bit AAC',
        media_specs_html:
          '<code>1080p</code> <code>WEB-DL</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code>',
        has_media_specs: '1',
        changes_diff: '📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n+ S04E06.strm',
        changes_diff_html:
          '<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n+ S04E06.strm</code></pre>',
        details_rich_html:
          '<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n+ S04E06.strm</code></pre>',
        details_rich_table_html:
          '<p><b>📁 葬送的芙莉莲 (2023) / Season 4</b></p>\n<table bordered striped compact><tr><th>变更</th><th>文件名</th></tr><tr><td>+\u00A0新增</td><td><code>S04E05.strm</code></td></tr><tr><td>+\u00A0新增</td><td><code>S04E06.strm</code></td></tr></table>',
        details_html:
          '<b>📁 葬送的芙莉莲 (2023) / Season 4</b>\n+\u00A0<code>S04E05.strm</code>\n+\u00A0<code>S04E06.strm</code>',
        timestamp: '2026-12-15 09:46:08',
        unix_time: '1797299168',
        timestamp_html: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
        tg_time: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
      },
    },
    {
      key: 'multi',
      label: '多目录',
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '⚡',
        event_label: '实时同步',
        task_name: 'Aniup',
        mode: 'RealtimeWebhook',
        mode_cn: '实时监听',
        trigger_source: '实时监听',
        duration: '48ms',
        stats_compact: '+3 STRM / -1 STRM',
        stats_summary: '+3 STRM / -1 STRM',
        strm_created: '3',
        strm_added: '3',
        strm_deleted: '1',
        meta_downloaded: '0',
        meta_added: '0',
        meta_deleted: '0',
        folder_count: '2',
        folder_count_label: '2 目录',
        change_count: '4',
        top_folder: '葬送的芙莉莲 (2023) / Season 4',
        first_item: 'S04E05.strm',
        changes_diff:
          '📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ S01E01.strm\n+ S01E02.strm\n- 旧版样片.strm',
        changes_diff_html:
          '<details><summary>📁 变更明细（2 目录 · 4 项）</summary>\n<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ S01E01.strm\n+ S01E02.strm\n- 旧版样片.strm</code></pre>\n</details>',
        details_rich_html:
          '<details><summary>📁 变更明细（2 目录 · 4 项）</summary>\n<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E05.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ S01E01.strm\n+ S01E02.strm\n- 旧版样片.strm</code></pre>\n</details>',
        details_rich_table_html:
          '<details><summary>📁 变更明细（2 目录 · 4 项）</summary>\n<table bordered striped compact><tr><th>变更</th><th>文件名</th></tr><tr><td>+\u00A0新增</td><td><code>S04E05.strm</code></td></tr><tr><td>-\u00A0删除</td><td><code>旧版样片.strm</code></td></tr></table>\n</details>',
        details_html:
          '<blockquote expandable><b>📁 葬送的芙莉莲 (2023) / Season 4</b>\n+\u00A0<code>S04E05.strm</code>\n\n<b>📁 启示录酒店 (2025) / Season 1</b>\n+\u00A0<code>S01E01.strm</code>\n-\u00A0<code>旧版样片.strm</code></blockquote>',
        timestamp: '2026-12-15 09:46:08',
        unix_time: '1797299168',
        timestamp_html: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
        tg_time: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
      },
    },
  ],
  sync_task: [
    {
      key: 'multi',
      label: '多目录',
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '📦',
        event_label: '同步完成',
        task_name: 'Aniup',
        mode: 'FullTreeSync',
        mode_cn: '全量同步',
        trigger_source: '全量同步',
        duration: '1.8s',
        stats_compact: '+6 STRM / -2 STRM / 元数据 +4',
        stats_summary: '+6 STRM / -2 STRM / 元数据 +4',
        strm_created: '6',
        strm_added: '6',
        strm_deleted: '2',
        meta_downloaded: '4',
        meta_added: '4',
        meta_deleted: '0',
        folder_count: '3',
        folder_count_label: '3 目录',
        change_count: '8',
        top_folder: '葬送的芙莉莲 (2023) / Season 4',
        first_item: 'S04E01.strm',
        changes_diff:
          '📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E01.strm\n+ S04E02.strm\n+ S04E03.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ 启示录酒店 S01E01.strm\n+ 启示录酒店 S01E02.strm\n- 旧版样片.strm\n\n📁 FX战士久留美 (2026) / Season 1\n+ S01E01.strm\n- S01E01.old.strm',
        changes_diff_html:
          '<details><summary>📁 变更明细（3 目录 · 8 项）</summary>\n<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E01.strm\n+ S04E02.strm\n+ S04E03.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ 启示录酒店 S01E01.strm\n+ 启示录酒店 S01E02.strm\n- 旧版样片.strm\n\n📁 FX战士久留美 (2026) / Season 1\n+ S01E01.strm\n- S01E01.old.strm</code></pre>\n</details>',
        details_rich_html:
          '<details><summary>📁 变更明细（3 目录 · 8 项）</summary>\n<pre><code class="language-diff">📁 葬送的芙莉莲 (2023) / Season 4\n+ S04E01.strm\n+ S04E02.strm\n+ S04E03.strm\n\n📁 启示录酒店 (2025) / Season 1\n+ 启示录酒店 S01E01.strm\n+ 启示录酒店 S01E02.strm\n- 旧版样片.strm\n\n📁 FX战士久留美 (2026) / Season 1\n+ S01E01.strm\n- S01E01.old.strm</code></pre>\n</details>',
        details_rich_table_html:
          '<details><summary>📁 变更明细（3 目录 · 8 项）</summary>\n<table bordered striped compact><tr><th>变更</th><th>文件名</th></tr><tr><td>+\u00A0新增</td><td><code>S04E01.strm</code></td></tr><tr><td>-\u00A0删除</td><td><code>旧版样片.strm</code></td></tr></table>\n</details>',
        details_html:
          '<blockquote expandable><b>📁 葬送的芙莉莲 (2023) / Season 4</b>\n+\u00A0<code>S04E01.strm</code>\n+\u00A0<code>S04E02.strm</code>\n\n<b>📁 启示录酒店 (2025) / Season 1</b>\n+\u00A0<code>启示录酒店 S01E01.strm</code>\n-\u00A0<code>旧版样片.strm</code></blockquote>',
        timestamp: '2026-12-15 09:46:08',
        unix_time: '1797299168',
        timestamp_html: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
        tg_time: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
      },
    },
    {
      key: 'single',
      label: '单目录',
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '📦',
        event_label: '同步完成',
        task_name: 'Movies',
        mode: 'Incremental',
        mode_cn: '增量同步',
        trigger_source: '增量同步',
        duration: '420ms',
        stats_compact: '+1 STRM / -1 STRM',
        stats_summary: '+1 STRM / -1 STRM',
        strm_created: '1',
        strm_added: '1',
        strm_deleted: '1',
        meta_downloaded: '0',
        meta_added: '0',
        meta_deleted: '0',
        folder_count: '1',
        folder_count_label: '',
        change_count: '2',
        top_folder: '铃芽之旅 (2022)',
        first_item: '铃芽之旅 (2022) 4K.strm',
        changes_diff: '📁 铃芽之旅 (2022)\n+ 铃芽之旅 (2022) 4K.strm\n- 铃芽之旅 (2022) 1080p.strm',
        changes_diff_html:
          '<pre><code class="language-diff">📁 铃芽之旅 (2022)\n+ 铃芽之旅 (2022) 4K.strm\n- 铃芽之旅 (2022) 1080p.strm</code></pre>',
        details_rich_html:
          '<pre><code class="language-diff">📁 铃芽之旅 (2022)\n+ 铃芽之旅 (2022) 4K.strm\n- 铃芽之旅 (2022) 1080p.strm</code></pre>',
        details_rich_table_html:
          '<table bordered striped compact><tr><th>变更</th><th>文件名</th></tr><tr><td>+\u00A0新增</td><td><code>铃芽之旅 (2022) 4K.strm</code></td></tr><tr><td>-\u00A0删除</td><td><code>铃芽之旅 (2022) 1080p.strm</code></td></tr></table>',
        details_html:
          '<b>📁 铃芽之旅 (2022)</b>\n+\u00A0<code>铃芽之旅 (2022) 4K.strm</code>\n-\u00A0<code>铃芽之旅 (2022) 1080p.strm</code>',
        timestamp: '2026-12-15 09:46:08',
        unix_time: '1797299168',
        timestamp_html: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
        tg_time: '<tg-time unix="1797299168" format="dT">2026-12-15 09:46:08</tg-time>',
      },
    },
  ],
  emby_event: [
    {
      key: 'episode',
      label: '剧集',
      hasPoster: true,
      hasButtons: true,
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '📺',
        kind_cn: '剧集',
        category_path: '剧集 / 动漫番剧',
        header_name: '葬送的芙莉莲 S01 E09-E12',
        title_link_html:
          '<a href="https://emby.example.com/web/index.html#!/item?id=102488">葬送的芙莉莲 S01 E09-E12</a>',
        title: '葬送的芙莉莲',
        episode_label: 'S01 E09-E12',
        season_episode: 'S01 E09-E12',
        year: '2023',
        rating: '8.9/10',
        library_name: '动漫番剧',
        quality: 'WEB-DL 1080p',
        quality_html: '<code>WEB-DL 1080p</code>',
        resolution: '1080p',
        media_source: 'WEB-DL',
        video_codec: 'HEVC',
        hdr_range: '',
        bit_depth: '10bit',
        audio_codec: 'AAC',
        release_group: 'NC-Raws',
        language: '简繁日内封',
        video_specs: '1080p HEVC 10bit',
        video_specs_html: '<code>1080p</code> <code>HEVC</code> <code>10bit</code>',
        media_specs: '1080p WEB-DL HEVC 10bit AAC',
        media_specs_html:
          '<code>1080p</code> <code>WEB-DL</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code>',
        has_media_specs: '1',
        tmdb_id: '209867',
        tmdb_url: 'https://www.themoviedb.org/tv/209867',
        imdb_id: 'tt22248376',
        imdb_url: 'https://www.imdb.com/title/tt22248376/',
        has_ids: '1',
        both_ids: '1',
        overview: '打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上追寻人类情感与记忆的旅途。',
        item_path:
          '/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].strm',
        public_link: 'https://emby.example.com/web/index.html#!/item?id=102488',
        emby_url: 'https://emby.example.com/web/index.html#!/item?id=102488',
        play_url: 'https://emby.example.com/web/index.html#!/item?id=102488',
        poster_html: '<img src="tg://photo?id=poster" alt="海报"/>',
        timestamp: '2026-12-15 09:40:05',
        unix_time: '1797298805',
        timestamp_html: '<tg-time unix="1797298805" format="dT">2026-12-15 09:40:05</tg-time>',
        tg_time: '<tg-time unix="1797298805" format="dT">2026-12-15 09:40:05</tg-time>',
      },
    },
    {
      key: 'movie',
      label: '电影',
      hasPoster: true,
      hasButtons: true,
      sampleVars: {
        app_name: 'StrmFlow',
        icon: '🎬',
        kind_cn: '电影',
        category_path: '电影 / 4K 动画电影',
        header_name: '铃芽之旅 (2022)',
        title_link_html:
          '<a href="https://emby.example.com/web/index.html#!/item?id=204899">铃芽之旅 (2022)</a>',
        title: '铃芽之旅',
        episode_label: '',
        season_episode: '',
        year: '2022',
        rating: '8.1/10',
        library_name: '4K 动画电影',
        quality: 'REMUX 2160p',
        quality_html: '<code>REMUX 2160p</code>',
        resolution: '2160p',
        media_source: 'REMUX',
        video_codec: 'HEVC',
        hdr_range: 'DoVi',
        bit_depth: '10bit',
        audio_codec: 'TrueHD Atmos',
        release_group: 'WiKi',
        language: '',
        video_specs: '2160p HEVC DoVi',
        video_specs_html: '<code>2160p</code> <code>HEVC</code> <code>DoVi</code>',
        media_specs: '2160p REMUX HEVC DoVi TrueHD Atmos',
        media_specs_html:
          '<code>2160p</code> <code>REMUX</code> <code>HEVC</code> <code>DoVi</code> <code>TrueHD Atmos</code>',
        has_media_specs: '1',
        tmdb_id: '916224',
        tmdb_url: 'https://www.themoviedb.org/movie/916224',
        imdb_id: 'tt16428256',
        imdb_url: 'https://www.imdb.com/title/tt16428256/',
        has_ids: '1',
        both_ids: '1',
        overview:
          '住在九州静谧小镇的少女铃芽，与寻找神秘之门的青年草太相遇，踏上关闭灾厄之门的日本环岛之旅。',
        item_path:
          '/media/Movies/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.strm',
        public_link: 'https://emby.example.com/web/index.html#!/item?id=204899',
        emby_url: 'https://emby.example.com/web/index.html#!/item?id=204899',
        play_url: 'https://emby.example.com/web/index.html#!/item?id=204899',
        poster_html: '<img src="tg://photo?id=poster" alt="海报"/>',
        timestamp: '2026-12-15 09:40:05',
        unix_time: '1797298805',
        timestamp_html: '<tg-time unix="1797298805" format="dT">2026-12-15 09:40:05</tg-time>',
        tg_time: '<tg-time unix="1797298805" format="dT">2026-12-15 09:40:05</tg-time>',
      },
    },
  ],
  circuit_breaker: [
    {
      key: 'delete_guard',
      label: '删除熔断',
      sampleVars: {
        app_name: 'StrmFlow',
        title: '删除保护熔断已触发',
        content:
          '任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。',
        task_name: '完结动漫',
        threshold_summary: '待删 312 / 上限 200',
        status_text: '已暂停自动清理 · 待人工审批',
        action_hint: '请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。',
        alert_table_html:
          '<table bordered striped compact>\n<tr><td>📌\u00A0触发任务</td><td><b>完结动漫</b></td></tr>\n<tr><td>🛡️\u00A0熔断阈值</td><td><b>待删 312 / 上限 200</b></td></tr>\n<tr><td>🔒\u00A0处置状态</td><td>已暂停自动清理 · 待人工审批</td></tr>\n</table>\n<hr/>\n<p><b>处理指引</b><br>请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。</p>',
        timestamp: '2026-12-15 09:34:09',
        unix_time: '1797298449',
        timestamp_html: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
        tg_time: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
      },
    },
    {
      key: 'runtime_error',
      label: '同步异常',
      sampleVars: {
        app_name: 'StrmFlow',
        title: '网盘同步异常告警',
        content:
          '任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。',
        task_name: 'Aniup',
        threshold_summary: '',
        status_text: '上游接口返回 429 限流，已自动退避重试',
        action_hint: '系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。',
        alert_table_html:
          '<table bordered striped compact>\n<tr><td>📌\u00A0任务</td><td><b>Aniup</b></td></tr>\n<tr><td>⏸️\u00A0状态</td><td>上游接口返回 429 限流，已自动退避重试</td></tr>\n<tr><td>⚠️\u00A0原因</td><td>Google Drive API 配额短暂超限（已挂起本次增量任务）</td></tr>\n</table>\n<hr/>\n<p><b>处理指引</b><br>系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。</p>',
        timestamp: '2026-12-15 09:34:09',
        unix_time: '1797298449',
        timestamp_html: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
        tg_time: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
      },
    },
  ],
};

export function getPresetTemplate(
  preset: string,
  event: TelegramTemplateEventKey,
  mode: TelegramRenderMode = 'rich'
): string {
  const p = (preset || 'compact').trim();
  if (mode === 'rich') {
    if (event === 'realtime_strm' || event === 'sync_task') {
      if (p === 'minimal') {
        return '<p><b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}</p>';
      }
      return '<p><b>{{icon}} {{event_label}} · {{task_name}}</b></p>\n<table bordered striped compact>\n<tr><td>⚙️\u00A0模式</td><td><b>{{mode_cn}}</b> · ⏱️ <b>{{duration}}</b></td></tr>\n<tr><td>📊\u00A0统计</td><td><b>{{stats_compact}}</b>{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}</td></tr>\n</table>\n{{#if changes_diff_html}}\n{{changes_diff_html}}\n{{/if}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>';
    }
    if (event === 'emby_event') {
      if (p === 'minimal') {
        return '<p><b>{{icon}} {{title_link_html}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}</p>';
      }
      if (p === 'detailed') {
        return '{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u00A0媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u00A0评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u00A0质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u00A0制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u00A0语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u00A0TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n{{#if item_path}}<tr><td>📍\u00A0路径</td><td><code>{{item_path}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>';
      }
      return '{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u00A0媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u00A0评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u00A0质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u00A0制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u00A0语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u00A0TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>';
    }
    if (p === 'minimal') {
      return '<p><b>🚨 {{title}}</b> · {{content}}</p>';
    }
    return '<p><b>🚨 {{title}}</b></p>\n{{alert_table_html}}\n<footer>🕒 {{timestamp_html}} · StrmFlow 安全守护</footer>';
  }

  if (event === 'realtime_strm' || event === 'sync_task') {
    if (p === 'minimal') {
      return '<b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}';
    }
    return '<b>{{icon}} {{event_label}} · {{task_name}}</b>\n\n⚙️ 模式：{{mode_cn}} · ⏱️ 耗时：{{duration}}\n📊 统计：{{stats_compact}}{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}\n{{#if details_html}}\n\n{{details_html}}\n{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>';
  }
  if (event === 'emby_event') {
    if (p === 'minimal') {
      return '<b>{{icon}} {{header_name}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}';
    }
    if (p === 'detailed') {
      return '<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}\n{{#if item_path}}📍 路径：<code>{{item_path}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>';
    }
    return '<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>';
  }
  if (p === 'minimal') {
    return '<b>🚨 {{title}}</b> · {{content}}';
  }
  return '<b>🚨 {{title}}</b>\n\n{{content}}\n\n<i>🕒 {{timestamp_html}}</i>';
}

export function getBlankTemplate(
  event: TelegramTemplateEventKey,
  mode: TelegramRenderMode
): string {
  if (mode === 'rich') {
    if (event === 'emby_event') {
      return '{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b></p>\n<table bordered striped compact>\n<tr><td>📂\u00A0媒体库</td><td><b>{{library_name}}</b></td></tr>\n{{#if quality}}<tr><td>💎\u00A0质量</td><td>{{quality_html}}</td></tr>{{/if}}\n</table>\n<footer>🕒 {{timestamp_html}}</footer>';
    }
    if (event === 'circuit_breaker') {
      return '<p><b>🚨 {{title}}</b></p>\n<p>{{content}}</p>\n<footer>🕒 {{timestamp_html}}</footer>';
    }
    return '<p><b>{{icon}} {{task_name}}</b></p>\n<p>{{stats_compact}}</p>\n<footer>🕒 {{timestamp_html}}</footer>';
  }
  if (event === 'emby_event') {
    return '<b>{{icon}} {{title_link_html}}</b>\n\n📂 媒体库：{{library_name}}\n<i>🕒 {{timestamp_html}}</i>';
  }
  if (event === 'circuit_breaker') {
    return '<b>🚨 {{title}}</b>\n\n{{content}}\n<i>🕒 {{timestamp_html}}</i>';
  }
  return '<b>{{icon}} {{task_name}}</b>\n{{stats_compact}}\n<i>🕒 {{timestamp_html}}</i>';
}

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

const RAW_HTML_VARS = new Set([
  'details_html',
  'details_rich_html',
  'details_rich_table_html',
  'changes_diff_html',
  'quality_html',
  'video_specs_html',
  'media_specs_html',
  'timestamp_html',
  'tg_time',
  'poster_html',
  'title_link_html',
  'alert_table_html',
]);

function resolveIfBlocks(template: string, vars: Record<string, string>): string {
  const evalRange = (src: string): string => {
    let out = '';
    let pos = 0;
    while (pos < src.length) {
      const openIdx = src.indexOf('{{#if ', pos);
      if (openIdx === -1) {
        out += src.slice(pos);
        break;
      }
      out += src.slice(pos, openIdx);
      const headEnd = src.indexOf('}}', openIdx);
      if (headEnd === -1) {
        out += src.slice(openIdx);
        break;
      }
      const varName = src.slice(openIdx + 6, headEnd).trim();
      const bodyStart = headEnd + 2;

      let depth = 1;
      let scan = bodyStart;
      let elseStart = -1;
      let elseEnd = -1;
      let closeStart = -1;
      let closeEnd = -1;

      while (scan < src.length) {
        const tokIdx = src.indexOf('{{', scan);
        if (tokIdx === -1) break;
        const tokEndIdx = src.indexOf('}}', tokIdx + 2);
        if (tokEndIdx === -1) break;
        const tokEnd = tokEndIdx + 2;
        const inner = src.slice(tokIdx + 2, tokEndIdx).trim();
        if (inner.startsWith('#if ')) {
          depth += 1;
        } else if (inner === 'else' && depth === 1 && elseStart === -1) {
          elseStart = tokIdx;
          elseEnd = tokEnd;
        } else if (inner === '/if') {
          depth -= 1;
          if (depth === 0) {
            closeStart = tokIdx;
            closeEnd = tokEnd;
            break;
          }
        }
        scan = tokEnd;
      }

      if (closeStart === -1) {
        out += src.slice(openIdx);
        break;
      }

      const truthy = Boolean(vars[varName]?.trim());
      const chosen =
        elseStart !== -1
          ? truthy
            ? src.slice(bodyStart, elseStart)
            : src.slice(elseEnd, closeStart)
          : truthy
            ? src.slice(bodyStart, closeStart)
            : '';

      out += evalRange(chosen);
      pos = closeEnd;
    }
    return out;
  };
  return evalRange(template);
}

export function renderTelegramTemplatePreview(
  template: string,
  event: TelegramTemplateEventKey,
  scenarioKey?: string
): string {
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const scenario = scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0];
  const vars = scenario.sampleVars;
  const resolved = resolveIfBlocks(template, vars).replace(
    /\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g,
    (_m, key: string) => {
      const val = vars[key];
      if (!val) return '';
      return RAW_HTML_VARS.has(key) ? val : escapeHtml(val);
    }
  );
  return resolved.replace(/\n{3,}/g, '\n\n').trim();
}

export interface PreviewInlineButton {
  text: string;
  url: string;
  style?: string;
}

export function getDefaultInlineButtons(event: TelegramTemplateEventKey): PreviewInlineButton[][] {
  if (event === 'emby_event') {
    return [
      [{ text: '▶️ 在 Emby 中播放', url: '{{emby_url}}', style: 'primary' }],
      [
        { text: '🎬 TMDB', url: '{{tmdb_url}}', style: '' },
        { text: '🎞️ IMDb', url: '{{imdb_url}}', style: '' },
      ],
    ];
  }
  return [];
}

export function cloneInlineButtonRows(rows: PreviewInlineButton[][]): PreviewInlineButton[][] {
  return rows.map((row) => row.map((btn) => ({ ...btn, style: btn.style ?? '' })));
}

export function inlineButtonsEqual(
  a: PreviewInlineButton[][],
  b: PreviewInlineButton[][]
): boolean {
  if (a.length !== b.length) return false;
  return a.every((rowA, ri) => {
    const rowB = b[ri];
    if (rowA.length !== rowB.length) return false;
    return rowA.every(
      (btnA, bi) =>
        btnA.text.trim() === rowB[bi].text.trim() &&
        btnA.url.trim() === rowB[bi].url.trim() &&
        (btnA.style ?? '').trim() === (rowB[bi].style ?? '').trim()
    );
  });
}

function interpolateRawVars(tpl: string, vars: Record<string, string>): string {
  return tpl.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (_m, key: string) => vars[key] ?? '');
}

export function resolveInlineButtonsPreview(
  rows: PreviewInlineButton[][],
  event: TelegramTemplateEventKey,
  scenarioKey?: string
): PreviewInlineButton[][] {
  const scenarios = TELEGRAM_EVENT_SCENARIOS[event];
  const scenario = scenarios.find((s) => s.key === scenarioKey) ?? scenarios[0];
  const vars = scenario.sampleVars;
  const out: PreviewInlineButton[][] = [];
  for (const row of rows.slice(0, 8)) {
    const renderedRow: PreviewInlineButton[] = [];
    for (const btn of row.slice(0, 4)) {
      const text = resolveIfBlocks(btn.text, vars);
      const renderedText = interpolateRawVars(text, vars).trim();
      const url = interpolateRawVars(resolveIfBlocks(btn.url, vars), vars).trim();
      if (!renderedText || !url || /\s/.test(url)) continue;
      let validUrl = false;
      try {
        const parsed = new URL(url);
        validUrl =
          parsed.protocol === 'tg:' ||
          ((parsed.protocol === 'https:' || parsed.protocol === 'http:') &&
            parsed.hostname.length > 0);
      } catch {
        validUrl = false;
      }
      if (!validUrl) continue;
      renderedRow.push({ text: renderedText, url, style: btn.style ?? '' });
    }
    if (renderedRow.length > 0) {
      out.push(renderedRow);
    }
  }
  return out;
}
