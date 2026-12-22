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

export interface TelegramScenarioMeta {
  key: string;
  label: string;
  hasPoster?: boolean;
  hasButtons?: boolean;
}

export interface TelegramScenarioSpec extends TelegramScenarioMeta {
  sampleVars: Record<string, string>;
}

export interface PreviewInlineButton {
  text: string;
  url: string;
  style?: string;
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

export function resolveIfBlocks(template: string, vars: Record<string, string>): string {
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

export function renderTelegramTemplateWithVars(
  template: string,
  vars: Record<string, string>
): string {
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

export function resolveInlineButtonsWithVars(
  rows: PreviewInlineButton[][],
  vars: Record<string, string>
): PreviewInlineButton[][] {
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
