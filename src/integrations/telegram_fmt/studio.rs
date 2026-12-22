use super::super::notifications::EmbyMediaNotifyCard;
use super::super::telegram_rich_validator::{
    validate_telegram_rich_html, validate_telegram_standard_html, validate_template_syntax,
    TemplateDiagnostic, TELEGRAM_EMBY_CAPTION_MAX_CHARS, TELEGRAM_STANDARD_HTML_MAX_CHARS,
};
use super::emby_card::{render_emby_telegram_html, render_emby_telegram_rich_html};
use super::generic::{render_generic_telegram_html, render_generic_telegram_rich_html};
use super::presets::{preset_template_for, rich_html_preset_template_for};
use super::sync_render::{render_sync_telegram_html, render_sync_telegram_rich_html};
use super::template::collapse_excess_blank_lines;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramStudioScenarioPreview {
    pub scenario: String,
    pub label: String,
    pub standard_html: String,
    pub rich_html: String,
    pub has_poster: bool,
    pub has_buttons: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramTemplateValidationResult {
    pub valid: bool,
    pub standard_errors: Vec<TemplateDiagnostic>,
    pub rich_errors: Vec<TemplateDiagnostic>,
    pub warnings: Vec<TemplateDiagnostic>,
    pub previews: Vec<TelegramStudioScenarioPreview>,
}

pub struct TelegramStudioSample {
    pub scenario: &'static str,
    pub label: &'static str,
    pub sync_stats: Option<SyncExecutionStats>,
    pub sync_events: Vec<DownstreamChangeEvent>,
    pub emby_card: Option<EmbyMediaNotifyCard>,
    pub generic_title: String,
    pub generic_content: String,
}

pub fn build_telegram_studio_samples(event: &str) -> Vec<TelegramStudioSample> {
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    match event {
        "realtime_strm" => vec![
            TelegramStudioSample {
                scenario: "single",
                label: "单目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "RealtimeWebhook".into(),
                    duration_ms: 12,
                    strm_created: 2,
                    meta_downloaded: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path:
                            "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E05 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                                .into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path:
                            "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E06 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                                .into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E06.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "multi",
                label: "多目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "RealtimeWebhook".into(),
                    duration_ms: 48,
                    strm_created: 3,
                    strm_deleted: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        "sync_task" => vec![
            TelegramStudioSample {
                scenario: "multi",
                label: "多目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "FullTreeSync".into(),
                    duration_ms: 1840,
                    strm_created: 6,
                    strm_deleted: 2,
                    meta_downloaded: 4,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.old.strm".into(),
                        local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.old.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "single",
                label: "单目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Movies".into(),
                    mode: "Incremental".into(),
                    duration_ms: 420,
                    strm_created: 2,
                    strm_deleted: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                        local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm".into(),
                        local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        "emby_event" => vec![
            TelegramStudioSample {
                scenario: "episode",
                label: "剧集",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: Some(EmbyMediaNotifyCard {
                    media_kind: "episode".into(),
                    title: "葬送的芙莉莲".into(),
                    episode_label: "S01 E09-E12".into(),
                    year: Some(2023),
                    rating: Some(8.9),
                    library_name: "动漫番剧".into(),
                    tmdb_id: "209867".into(),
                    imdb_id: "tt22248376".into(),
                    overview: "打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上追寻人类情感与记忆的旅途。".into(),
                    item_path: "/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].strm".into(),
                    public_link: "https://emby.example.com".into(),
                    timestamp: now_str.clone(),
                    item_id: "102488".into(),
                    series_id: "102400".into(),
                    season_number: Some(1),
                    episode_numbers: vec![9, 10, 11, 12],
                    resolution: "1080p".into(),
                    media_source: "WEB-DL".into(),
                    video_codec: "HEVC".into(),
                    bit_depth: "10bit".into(),
                    audio_codec: "AAC".into(),
                    release_group: "NC-Raws".into(),
                    language: "简繁日内封".into(),
                    ..Default::default()
                }),
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "movie",
                label: "电影",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: Some(EmbyMediaNotifyCard {
                    media_kind: "movie".into(),
                    title: "铃芽之旅".into(),
                    episode_label: String::new(),
                    year: Some(2022),
                    rating: Some(8.1),
                    library_name: "4K 动画电影".into(),
                    tmdb_id: "916224".into(),
                    imdb_id: "tt16428256".into(),
                    overview: "住在九州静谧小镇的少女铃芽，与寻找神秘之门的青年草太相遇，踏上关闭灾厄之门的日本环岛之旅。".into(),
                    item_path: "/media/Movies/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.strm".into(),
                    public_link: "https://emby.example.com".into(),
                    timestamp: now_str.clone(),
                    item_id: "204899".into(),
                    resolution: "2160p".into(),
                    media_source: "REMUX".into(),
                    video_codec: "HEVC".into(),
                    hdr_range: "DoVi".into(),
                    audio_codec: "TrueHD Atmos".into(),
                    release_group: "WiKi".into(),
                    ..Default::default()
                }),
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        _ => vec![
            TelegramStudioSample {
                scenario: "delete_guard",
                label: "删除熔断",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: None,
                generic_title: "删除保护熔断已触发".into(),
                generic_content: "任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。".into(),
            },
            TelegramStudioSample {
                scenario: "runtime_error",
                label: "同步异常",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: None,
                generic_title: "网盘同步异常告警".into(),
                generic_content: "任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。".into(),
            },
        ],
    }
}

pub fn validate_telegram_template_draft(
    event: &str,
    preset: &str,
    standard_template: &str,
    rich_html: &str,
) -> TelegramTemplateValidationResult {
    let eff_event = match event.trim() {
        "realtime_strm" | "sync_task" | "emby_event" | "circuit_breaker" => event.trim(),
        _ => "realtime_strm",
    };
    let eff_preset = if preset.trim().is_empty() {
        "compact"
    } else {
        preset.trim()
    };
    let effective_std = if standard_template.trim().is_empty() {
        preset_template_for(eff_preset, eff_event)
    } else {
        standard_template
    };
    let effective_rich = if rich_html.trim().is_empty() {
        rich_html_preset_template_for(eff_preset, eff_event)
    } else {
        rich_html
    };

    let mut standard_errors = validate_template_syntax(effective_std, "standard");
    let std_max = if eff_event == "emby_event" {
        TELEGRAM_EMBY_CAPTION_MAX_CHARS
    } else {
        TELEGRAM_STANDARD_HTML_MAX_CHARS
    };
    let (std_html_errs, mut warnings) =
        validate_telegram_standard_html(effective_std, true, false, std_max);
    standard_errors.extend(std_html_errs);

    let mut rich_errors = validate_template_syntax(effective_rich, "rich");
    let (rich_html_errs, rich_warns) = validate_telegram_rich_html(effective_rich, true, false);
    rich_errors.extend(rich_html_errs);
    warnings.extend(rich_warns);

    let samples = build_telegram_studio_samples(eff_event);
    let mut tg_draft = TelegramChannelConfig {
        template_preset: eff_preset.to_string(),
        ..Default::default()
    };
    if !standard_template.trim().is_empty() {
        tg_draft
            .custom_templates
            .insert(eff_event.to_string(), standard_template.to_string());
    }
    if !rich_html.trim().is_empty() {
        tg_draft
            .custom_rich_templates
            .insert(eff_event.to_string(), rich_html.to_string());
    }

    let mut previews: Vec<TelegramStudioScenarioPreview> = Vec::with_capacity(samples.len());
    let mut seen_msgs: HashSet<String> = standard_errors
        .iter()
        .chain(rich_errors.iter())
        .map(|d| format!("{}|{}", d.target, d.message))
        .collect();

    for sample in &samples {
        let (std_out, rich_out, has_poster, has_buttons) = match eff_event {
            "realtime_strm" | "sync_task" => {
                let stats = sample.sync_stats.as_ref().expect("sync sample stats");
                (
                    render_sync_telegram_html(&tg_draft, eff_event, stats, &sample.sync_events),
                    render_sync_telegram_rich_html(
                        &tg_draft,
                        eff_event,
                        stats,
                        &sample.sync_events,
                    ),
                    false,
                    false,
                )
            }
            "emby_event" => {
                let card = sample.emby_card.as_ref().expect("emby sample card");
                (
                    render_emby_telegram_html(&tg_draft, card),
                    render_emby_telegram_rich_html(&tg_draft, card, false),
                    true,
                    true,
                )
            }
            _ => (
                render_generic_telegram_html(
                    &tg_draft,
                    eff_event,
                    &sample.generic_title,
                    &sample.generic_content,
                ),
                render_generic_telegram_rich_html(
                    &tg_draft,
                    eff_event,
                    &sample.generic_title,
                    &sample.generic_content,
                ),
                false,
                false,
            ),
        };

        if standard_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_standard_html(&std_out, false, true, std_max);
            for mut d in r_errs {
                let key = format!("standard|{}", d.message);
                if seen_msgs.insert(key) {
                    d.message = format!("（{} 渲染结果）{}", sample.label, d.message);
                    standard_errors.push(d);
                }
            }
            for w in r_warns {
                if seen_msgs.insert(format!("warn|standard|{}", w.message)) {
                    warnings.push(w);
                }
            }
        }
        if rich_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_rich_html(&rich_out, false, true);
            for mut d in r_errs {
                let key = format!("rich|{}", d.message);
                if seen_msgs.insert(key) {
                    d.message = format!("（{} 渲染结果）{}", sample.label, d.message);
                    rich_errors.push(d);
                }
            }
            for w in r_warns {
                if seen_msgs.insert(format!("warn|rich|{}", w.message)) {
                    warnings.push(w);
                }
            }
        }

        previews.push(TelegramStudioScenarioPreview {
            scenario: sample.scenario.to_string(),
            label: sample.label.to_string(),
            standard_html: std_out,
            rich_html: rich_out,
            has_poster,
            has_buttons,
        });
    }

    TelegramTemplateValidationResult {
        valid: standard_errors.is_empty() && rich_errors.is_empty(),
        standard_errors,
        rich_errors,
        warnings,
        previews,
    }
}
