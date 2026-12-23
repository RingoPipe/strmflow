import type { TelegramRenderMode, TelegramScenarioMeta, TelegramTemplateEventKey } from './types';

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

export const TELEGRAM_EVENT_SCENARIO_META: Record<
  TelegramTemplateEventKey,
  TelegramScenarioMeta[]
> = {
  realtime_strm: [
    { key: 'single', label: '单目录' },
    { key: 'multi', label: '多目录' },
  ],
  sync_task: [
    { key: 'multi', label: '多目录' },
    { key: 'single', label: '单目录' },
  ],
  emby_event: [
    { key: 'episode', label: '剧集', hasPoster: true, hasButtons: true },
    { key: 'movie', label: '电影', hasPoster: true, hasButtons: true },
  ],
  circuit_breaker: [
    { key: 'delete_guard', label: '删除熔断' },
    { key: 'runtime_error', label: '同步异常' },
  ],
};
