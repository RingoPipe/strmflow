export type TelegramTemplatePreset = 'compact' | 'detailed' | 'minimal' | 'emby_card';
export type TelegramTemplateEventKey =
  'realtime_strm' | 'sync_task' | 'emby_event' | 'circuit_breaker';

export interface TelegramPresetMeta {
  id: TelegramTemplatePreset;
  name: string;
  desc: string;
}

export const TELEGRAM_TEMPLATE_PRESETS: TelegramPresetMeta[] = [
  {
    id: 'compact',
    name: '精简卡片（推荐）',
    desc: '省略全 0 统计、双层番剧/季目录、超长明细自动折叠',
  },
  {
    id: 'detailed',
    name: '完整详情',
    desc: '展示同步模式、耗时、多目录树状明细与时间戳',
  },
  {
    id: 'minimal',
    name: '极简速报',
    desc: '单行高频速报，适合多任务频道低干扰推送',
  },
  {
    id: 'emby_card',
    name: '影院画报风',
    desc: '强化 Emby 评分、TMDB/IMDb 与折叠剧情简介排版',
  },
];

export const TELEGRAM_TEMPLATE_EVENTS: Array<{ key: TelegramTemplateEventKey; label: string }> = [
  { key: 'realtime_strm', label: '实时同步' },
  { key: 'sync_task', label: '全量任务' },
  { key: 'emby_event', label: 'Emby 入库' },
  { key: 'circuit_breaker', label: '异常与拦截告警' },
];

export const TELEGRAM_EVENT_VARIABLES: Record<
  TelegramTemplateEventKey,
  Array<{ token: string; label: string }>
> = {
  realtime_strm: [
    { token: '{{task_name}}', label: '任务名' },
    { token: '{{mode_cn}}', label: '同步模式' },
    { token: '{{duration}}', label: '耗时' },
    { token: '{{stats_compact}}', label: '精简统计' },
    { token: '{{details_html}}', label: '变更明细' },
    { token: '{{first_item}}', label: '首条文件' },
    { token: '{{timestamp}}', label: '时间' },
  ],
  sync_task: [
    { token: '{{task_name}}', label: '任务名' },
    { token: '{{mode_cn}}', label: '同步模式' },
    { token: '{{duration}}', label: '耗时' },
    { token: '{{stats_compact}}', label: '精简统计' },
    { token: '{{details_html}}', label: '变更明细' },
    { token: '{{strm_created}}', label: '新增数' },
    { token: '{{strm_deleted}}', label: '删除数' },
    { token: '{{timestamp}}', label: '时间' },
  ],
  emby_event: [
    { token: '{{header_name}}', label: '片名+集数' },
    { token: '{{kind_cn}}', label: '类型' },
    { token: '{{rating}}', label: '评分' },
    { token: '{{library_name}}', label: '媒体库' },
    { token: '{{tmdb_id}}', label: 'TMDB' },
    { token: '{{imdb_id}}', label: 'IMDb' },
    { token: '{{overview}}', label: '剧情简介' },
    { token: '{{timestamp}}', label: '时间' },
  ],
  circuit_breaker: [
    { token: '{{title}}', label: '告警标题' },
    { token: '{{content}}', label: '告警详情' },
    { token: '{{timestamp}}', label: '时间' },
  ],
};

export function getPresetTemplate(preset: string, eventKey: TelegramTemplateEventKey): string {
  const p = preset.trim() || 'compact';
  if (eventKey === 'realtime_strm' || eventKey === 'sync_task') {
    if (p === 'minimal') {
      return '<b>⚡ {{task_name}}</b> · <code>{{stats_compact}}</code>{{#if first_item}} · {{first_item}}{{/if}}';
    }
    if (p === 'detailed') {
      return '<b>{{icon}} {{event_label}} · {{task_name}}</b>\n模式：<code>{{mode_cn}}</code> · 耗时：<code>{{duration}}</code>\n统计：<code>{{stats_compact}}</code>\n{{#if details_html}}\n{{details_html}}\n{{/if}}\n<i>🕒 {{timestamp}}</i>';
    }
    return '<b>{{icon}} {{event_label}} · {{task_name}}</b>\n<code>{{stats_compact}}</code> · {{mode_cn}} ({{duration}})\n{{#if details_html}}\n{{details_html}}\n{{/if}}';
  }
  if (eventKey === 'emby_event') {
    if (p === 'minimal') {
      return '<b>{{icon}} {{header_name}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}';
    }
    if (p === 'detailed') {
      return '<b>{{icon}} 新入库 · {{header_name}}</b>\n类型：{{kind_cn}}{{#if rating}} · ⭐ <code>{{rating}}</code>{{/if}}{{#if library_name}}\n📂 媒体库：{{library_name}}{{/if}}{{#if tmdb_id}}\n🎬 TMDB：<code>{{tmdb_id}}</code>{{/if}}{{#if imdb_id}} · 🎞️ IMDb：<code>{{imdb_id}}</code>{{/if}}{{#if item_path}}\n📁 路径：<code>{{item_path}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n<i>🕒 {{timestamp}}</i>';
    }
    if (p === 'emby_card') {
      return '<b>{{icon}} {{header_name}}</b>\n{{#if rating}}⭐ <b>{{rating}}</b> · {{/if}}{{kind_cn}}{{#if library_name}} · 📂 {{library_name}}{{/if}}\n{{#if tmdb_id}}🎬 <code>{{tmdb_id}}</code>{{/if}}{{#if imdb_id}} · 🎞️ <code>{{imdb_id}}</code>{{/if}}\n{{#if overview}}\n<blockquote expandable>{{overview}}</blockquote>\n{{/if}}<i>🕒 {{timestamp}}</i>';
    }
    return '<b>{{icon}} 新入库 · {{header_name}}</b>\n{{#if rating}}⭐ <code>{{rating}}</code> · {{/if}}{{kind_cn}}{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if tmdb_id}} · TMDB <code>{{tmdb_id}}</code>{{/if}}\n{{#if overview}}\n<blockquote expandable>{{overview}}</blockquote>\n{{/if}}<i>🕒 {{timestamp}}</i>';
  }
  if (p === 'minimal') {
    return '<b>🚨 {{title}}</b> · {{content}}';
  }
  return '<b>🚨 {{title}}</b>\n\n<blockquote expandable>{{content}}</blockquote>\n<i>🕒 {{timestamp}}</i>';
}

const SAMPLE_VARS: Record<TelegramTemplateEventKey, Record<string, string>> = {
  realtime_strm: {
    icon: '⚡',
    event_label: '实时同步',
    task_name: 'Aniup',
    mode_cn: '实时监听',
    duration: '4ms',
    stats_compact: '+1 STRM · 元数据 +2',
    strm_created: '1',
    strm_deleted: '0',
    first_item: 'S04E05.strm',
    details_html:
      '<b>📂 葬送的芙莉莲 (2023) / Season 4</b>\n<code>+</code> S04E05.strm\n<code>+</code> S04E05.zh.ass',
    timestamp: '2026-12-14 23:20:08',
  },
  sync_task: {
    icon: '📦',
    event_label: '同步完成',
    task_name: '完结动漫',
    mode_cn: '全量同步',
    duration: '1.8s',
    stats_compact: '+12 STRM · -1 STRM',
    strm_created: '12',
    strm_deleted: '1',
    first_item: 'S01E01.strm',
    details_html:
      '<b>📂 启示录酒店 (2025) / Season 1</b>\n<code>+</code> 启示录酒店 S01E01.strm\n<code>+</code> 启示录酒店 S01E02.strm\n<code>-</code> 旧版样片.strm',
    timestamp: '2026-12-14 23:25:12',
  },
  emby_event: {
    icon: '📺',
    kind_cn: '剧集',
    header_name: '弹珠汽水瓶里的千岁同学 S01 E09-E12',
    title: '弹珠汽水瓶里的千岁同学',
    episode_label: 'S01 E09-E12',
    year: '2025',
    rating: '7.6/10',
    library_name: '动漫',
    tmdb_id: '261343',
    imdb_id: 'tt35769369',
    overview: '千岁朔就读于藤志高中，围绕青春与成长展开的校园群像故事。',
    item_path: '/mnt/strm/动漫/弹珠汽水瓶里的千岁同学/Season 1',
    timestamp: '2026-12-14 23:33:25',
  },
  circuit_breaker: {
    title: '删除保护熔断已触发',
    content: '任务「完结动漫」待删除数量 312 条超过安全阈值 (200)，已暂停自动删除。',
    timestamp: '2026-12-14 23:40:00',
  },
};

export function renderTelegramTemplatePreview(
  template: string,
  eventKey: TelegramTemplateEventKey
): string {
  const vars = SAMPLE_VARS[eventKey];
  const resolvedIf = template.replace(
    /\{\{#if\s+([a-zA-Z0-9_]+)\}\}([\s\S]*?)\{\{\/if\}\}/g,
    (_, key: string, body: string) => (vars[key]?.trim() ? body : '')
  );
  const resolvedVars = resolvedIf.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (_, key: string) => {
    return vars[key] ?? '';
  });
  return resolvedVars.replace(/\n{3,}/g, '\n\n').trim();
}
