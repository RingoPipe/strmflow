import type { TelegramRenderMode, TelegramTemplateEventKey } from './types';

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
