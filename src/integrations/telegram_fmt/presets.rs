pub(crate) fn preset_template_for(preset: &str, category: &str) -> &'static str {
    match (preset.trim(), category) {
        ("minimal", "realtime_strm" | "sync_task") => {
            "<b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}"
        }
        ("detailed", "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n\n⚙️ 模式：{{mode_cn}} · ⏱️ 耗时：{{duration}}\n📊 统计：{{stats_compact}}{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}\n{{#if details_html}}\n\n{{details_html}}\n{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        (_, "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n\n⚙️ 模式：{{mode_cn}} · ⏱️ 耗时：{{duration}}\n📊 统计：{{stats_compact}}{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}\n{{#if details_html}}\n\n{{details_html}}\n{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        ("minimal", "emby_event") => {
            "<b>{{icon}} {{header_name}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}"
        }
        ("detailed", "emby_event") => {
            "<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}\n{{#if item_path}}📍 路径：<code>{{item_path}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        (_, "emby_event") => {
            "<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        ("minimal", "circuit_breaker") => "<b>🚨 {{title}}</b> · {{content}}",
        (_, "circuit_breaker") => {
            "<b>🚨 {{title}}</b>\n\n{{content}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        _ => "<b>🔔 {{title}}</b>\n\n{{content}}\n\n<i>🕒 {{timestamp_html}}</i>",
    }
}

/// Default Rich Message HTML templates using a compact 2-column layout:
/// - `<p><b>...</b></p>` titles (avoids oversized `<h1>-<h6>` rendering)
/// - 2-column `<table bordered striped compact>` with `\u{00A0}` label locking for narrow screens
/// - Media library field and parsed media specs / release group
/// - Unified `language-diff` code block (inline for 1 folder, `<details>` for multiple folders)
pub(crate) fn rich_html_preset_template_for(preset: &str, category: &str) -> &'static str {
    match (preset.trim(), category) {
        ("minimal", "realtime_strm" | "sync_task") => {
            "<p><b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}</p>"
        }
        ("detailed", "realtime_strm" | "sync_task") => {
            "<p><b>{{icon}} {{event_label}} · {{task_name}}</b></p>\n<table bordered striped compact>\n<tr><td>⚙️\u{00A0}模式</td><td><b>{{mode_cn}}</b> · ⏱️ <b>{{duration}}</b></td></tr>\n<tr><td>📊\u{00A0}统计</td><td><b>{{stats_compact}}</b>{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}</td></tr>\n</table>\n{{#if changes_diff_html}}\n{{changes_diff_html}}\n{{/if}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
        (_, "realtime_strm" | "sync_task") => {
            "<p><b>{{icon}} {{event_label}} · {{task_name}}</b></p>\n<table bordered striped compact>\n<tr><td>⚙️\u{00A0}模式</td><td><b>{{mode_cn}}</b> · ⏱️ <b>{{duration}}</b></td></tr>\n<tr><td>📊\u{00A0}统计</td><td><b>{{stats_compact}}</b>{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}</td></tr>\n</table>\n{{#if changes_diff_html}}\n{{changes_diff_html}}\n{{/if}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
        ("minimal", "emby_event") => {
            "<p><b>{{icon}} {{title_link_html}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}</p>"
        }
        ("detailed", "emby_event") => {
            "{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u{00A0}媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u{00A0}评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u{00A0}质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u{00A0}制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u{00A0}语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u{00A0}TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n{{#if item_path}}<tr><td>📍\u{00A0}路径</td><td><code>{{item_path}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>"
        }
        (_, "emby_event") => {
            "{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u{00A0}媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u{00A0}评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u{00A0}质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u{00A0}制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u{00A0}语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u{00A0}TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>"
        }
        ("minimal", "circuit_breaker") => "<p><b>🚨 {{title}}</b> · {{content}}</p>",
        (_, "circuit_breaker") => {
            "<p><b>🚨 {{title}}</b></p>\n{{alert_table_html}}\n<footer>🕒 {{timestamp_html}} · StrmFlow 安全保护</footer>"
        }
        _ => {
            "<p><b>🔔 {{title}}</b></p>\n{{alert_table_html}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
    }
}
