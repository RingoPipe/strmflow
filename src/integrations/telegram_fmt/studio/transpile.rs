use super::super::presets::rich_html_preset_template_for;
use super::super::template::collapse_excess_blank_lines;

/// Transpiles a Standard Telegram HTML template into a Rich Message HTML template.
pub fn transpile_standard_to_rich_html(category: &str, standard_template: &str) -> String {
    let trimmed = standard_template.trim();
    if trimmed.is_empty() {
        return rich_html_preset_template_for("compact", category).to_string();
    }

    let normalized_src = trimmed.replace("{{/if}}{{#if ", "{{/if}}\n{{#if ");
    let mut title_line: Option<String> = None;
    let mut kv_pairs: Vec<(Option<String>, String, String)> = Vec::new();
    let mut detail_blocks: Vec<String> = Vec::new();
    let mut footer_line: Option<String> = None;

    for raw_line in normalized_src.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if title_line.is_none() && (line.starts_with("<b>") || line.starts_with("<strong>")) {
            title_line = Some(format!("<p>{}</p>", line));
            continue;
        }
        if line.contains("{{timestamp_html}}")
            || line.contains("{{tg_time}}")
            || line.contains("{{timestamp}}")
        {
            let cleaned = line
                .trim_start_matches("<i>")
                .trim_end_matches("</i>")
                .trim();
            let suffix = if category == "emby_event" {
                "Emby"
            } else if category == "circuit_breaker" {
                "StrmFlow 安全保护"
            } else {
                "StrmFlow"
            };
            footer_line = Some(format!("<footer>{} · {}</footer>", cleaned, suffix));
            continue;
        }
        if line.contains("{{details_html}}") {
            detail_blocks.push(line.replace("{{details_html}}", "{{changes_diff_html}}"));
            continue;
        }
        if line.contains("{{overview}}") {
            detail_blocks.push(
                "{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}"
                    .to_string(),
            );
            continue;
        }
        if line.contains("{{content}}") {
            detail_blocks.push("{{alert_table_html}}".to_string());
            continue;
        }

        // Split compound ` · ` KV segments on a single line only at top-level (if_depth == 0)
        let segs = split_top_level_middot(line);
        let mut parsed_any_kv = false;
        for seg in &segs {
            let s = seg.trim();
            if let Some((k_part, v_part)) = s.split_once('：') {
                let (clean_k, stripped_if_tokens) = strip_leading_if_wrapper(k_part.trim());
                let (clean_v, stripped_endif_count) = if !stripped_if_tokens.is_empty() {
                    strip_trailing_endif_wrapper(v_part.trim(), stripped_if_tokens.len())
                } else {
                    (v_part.trim().to_string(), 0)
                };
                let row_cond = if stripped_if_tokens.len() == 1 && stripped_endif_count == 1 {
                    stripped_if_tokens.into_iter().next()
                } else {
                    None
                };
                if !clean_k.is_empty()
                    && !clean_v.is_empty()
                    && clean_k.chars().count() <= 14
                    && !clean_k.contains('<')
                {
                    kv_pairs.push((row_cond, clean_k.replace(' ', "\u{00A0}"), clean_v));
                    parsed_any_kv = true;
                }
            }
        }
        if !parsed_any_kv {
            if line.starts_with("{{#if ") || line == "{{/if}}" {
                // Skip orphaned structural wrappers from multi-line standard templates
                continue;
            }
            detail_blocks.push(format!("<p>{}</p>", line));
        }
    }

    let mut out: Vec<String> = Vec::new();
    if category == "emby_event" {
        out.push("{{#if poster_html}}{{poster_html}}".to_string());
        if let Some(t) = title_line {
            out.push(format!("{{/if}}{}", t));
        } else {
            out.push("{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>".to_string());
        }
    } else if let Some(t) = title_line {
        out.push(t);
    }

    if !kv_pairs.is_empty() {
        let mut tbl = String::from("<table bordered striped compact>\n");
        for (row_cond, k, v) in &kv_pairs {
            if let Some(cond) = row_cond {
                tbl.push_str(&format!(
                    "{{{{#if {}}}}}<tr><td>{}</td><td>{}</td></tr>{{{{/if}}}}\n",
                    cond, k, v
                ));
            } else {
                tbl.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>\n", k, v));
            }
        }
        tbl.push_str("</table>");
        out.push(tbl);
    }

    for blk in detail_blocks {
        out.push(blk);
    }
    if let Some(f) = footer_line {
        out.push(f);
    }

    collapse_excess_blank_lines(&out.join("\n"))
}

fn split_top_level_middot(line: &str) -> Vec<&str> {
    let sep = " · ";
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with("{{#if ") {
            if let Some(end) = rest.find("}}") {
                depth += 1;
                i += end + 2;
                continue;
            }
        } else if rest.starts_with("{{/if}}") {
            depth = depth.saturating_sub(1);
            i += 7;
            continue;
        } else if depth == 0 && rest.starts_with(sep) {
            parts.push(&line[start..i]);
            i += sep.len();
            start = i;
            continue;
        }
        let ch_len = rest.chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
    }
    parts.push(&line[start..]);
    parts
}

fn strip_leading_if_wrapper(s: &str) -> (String, Vec<String>) {
    let mut cur = s.trim();
    let mut vars = Vec::new();
    while cur.starts_with("{{#if ") {
        if let Some(end) = cur.find("}}") {
            let var = cur[6..end].trim().to_string();
            cur = cur[end + 2..].trim();
            vars.push(var);
        } else {
            break;
        }
    }
    (cur.to_string(), vars)
}

fn strip_trailing_endif_wrapper(s: &str, max_count: usize) -> (String, usize) {
    let mut cur = s.trim();
    let mut stripped_count = 0usize;
    while stripped_count < max_count {
        if let Some(stripped) = cur.strip_suffix("{{/if}}") {
            cur = stripped.trim();
            stripped_count += 1;
        } else {
            break;
        }
    }
    (cur.to_string(), stripped_count)
}
