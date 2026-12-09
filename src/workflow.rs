use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::*;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use futures::future::join_all;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use uuid::Uuid;

// ============================================================================
// Zero-Dependency 5-Field Cron Matcher (min hour dom month dow, Local TZ)
// ============================================================================

fn parse_cron_field(expr: &str, min_val: u32, max_val: u32, is_dow: bool) -> Result<Vec<u32>> {
    let mut vals: HashSet<u32> = HashSet::new();
    for raw_part in expr.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            bail!("Empty cron field part in '{}'", expr);
        }
        let (range_s, step) = if let Some((l, r)) = part.split_once('/') {
            let st: u32 = r
                .trim()
                .parse()
                .map_err(|_| anyhow!("Invalid cron step '{}'", part))?;
            if st == 0 {
                bail!("Cron step cannot be 0 in '{}'", part);
            }
            (l.trim(), st)
        } else {
            (part, 1u32)
        };

        let (start, end) = if range_s == "*" {
            (min_val, max_val)
        } else if let Some((a_s, b_s)) = range_s.split_once('-') {
            let mut a: u32 = a_s
                .trim()
                .parse()
                .map_err(|_| anyhow!("Invalid cron range start '{}'", part))?;
            let mut b: u32 = b_s
                .trim()
                .parse()
                .map_err(|_| anyhow!("Invalid cron range end '{}'", part))?;
            if is_dow {
                if a == 7 {
                    a = 0;
                }
                if b == 7 {
                    b = 6;
                }
            }
            if a < min_val || b > max_val || a > b {
                bail!("Cron range out of bounds in '{}'", part);
            }
            (a, b)
        } else {
            let mut v: u32 = range_s
                .parse()
                .map_err(|_| anyhow!("Invalid cron number '{}'", part))?;
            if is_dow && v == 7 {
                v = 0;
            }
            if v < min_val || v > max_val {
                bail!("Cron value out of bounds in '{}'", part);
            }
            if step == 1 {
                (v, v)
            } else {
                (v, max_val)
            }
        };

        let mut cur = start;
        while cur <= end {
            vals.insert(cur);
            cur = cur.saturating_add(step);
            if cur > end || cur < start {
                break;
            }
        }
    }
    let mut out: Vec<u32> = vals.into_iter().collect();
    out.sort_unstable();
    Ok(out)
}

pub fn validate_cron_expr(expr: &str) -> Result<()> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        bail!("Cron 表达式必须是 5 段（分 时 日 月 周），例如 '0 3 * * *'");
    }
    parse_cron_field(parts[0], 0, 59, false)?;
    parse_cron_field(parts[1], 0, 23, false)?;
    parse_cron_field(parts[2], 1, 31, false)?;
    parse_cron_field(parts[3], 1, 12, false)?;
    parse_cron_field(parts[4], 0, 6, true)?;
    Ok(())
}

pub fn cron_matches_local(expr: &str, dt: &DateTime<Local>) -> Result<bool> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        bail!("Invalid 5-field cron expression '{}'", expr);
    }
    let mins = parse_cron_field(parts[0], 0, 59, false)?;
    let hours = parse_cron_field(parts[1], 0, 23, false)?;
    let doms = parse_cron_field(parts[2], 1, 31, false)?;
    let months = parse_cron_field(parts[3], 1, 12, false)?;
    let dows = parse_cron_field(parts[4], 0, 6, true)?;

    let m = dt.minute();
    let h = dt.hour();
    let dom = dt.day();
    let mon = dt.month();
    let dow = dt.weekday().num_days_from_sunday();

    Ok(mins.contains(&m)
        && hours.contains(&h)
        && doms.contains(&dom)
        && months.contains(&mon)
        && dows.contains(&dow))
}

// ============================================================================
// DAG Validation (Cycle Detection & Integrity Check)
// ============================================================================

pub fn validate_workflow_dag(wf: &WorkflowDefinition) -> Result<()> {
    let mut ids: HashSet<&str> = HashSet::new();
    for n in &wf.nodes {
        if n.id.trim().is_empty() {
            bail!("工作流节点 ID 不能为空");
        }
        if !ids.insert(n.id.as_str()) {
            bail!("工作流存在重复节点 ID '{}'", n.id);
        }
        if n.kind == "trigger_cron" {
            let expr = n
                .config
                .get("cron")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !expr.is_empty() {
                validate_cron_expr(expr)?;
            }
        }
    }

    let mut in_deg: HashMap<&str, usize> = wf.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &wf.edges {
        if e.source == e.target {
            bail!("节点 '{}' 不能连线到自身", e.source);
        }
        if !ids.contains(e.source.as_str()) || !ids.contains(e.target.as_str()) {
            bail!("存在指向不存在节点的连线 ({} -> {})", e.source, e.target);
        }
        adj.entry(e.source.as_str())
            .or_default()
            .push(e.target.as_str());
        *in_deg.entry(e.target.as_str()).or_insert(0) += 1;
    }

    let mut q: VecDeque<&str> = in_deg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut visited = 0usize;
    while let Some(u) = q.pop_front() {
        visited += 1;
        if let Some(nexts) = adj.get(u) {
            for &v in nexts {
                if let Some(d) = in_deg.get_mut(v) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        q.push_back(v);
                    }
                }
            }
        }
    }

    if visited != wf.nodes.len() {
        bail!("工作流画布存在循环连线（有环图），请先断开回环后再保存或执行");
    }
    Ok(())
}

// ============================================================================
// DAG Parallel & Conditional Execution Engine
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeState {
    Pending,
    Active,
    Inactive,
}

#[derive(Debug, Clone, Default)]
struct UpstreamContext {
    ok: bool,
    strm_created: usize,
    strm_deleted: usize,
    changed_count: usize,
    dedupe_found: usize,
    summaries: Vec<String>,
    trigger_payload: Value,
}

#[derive(Debug, Clone)]
struct NodeExecResult {
    run: WorkflowNodeRun,
    dedupe_found: usize,
}

fn render_template(
    tpl: &str,
    wf_name: &str,
    trigger_source: &str,
    ctx: &UpstreamContext,
) -> String {
    let summary = if ctx.summaries.is_empty() {
        "上游已完成".to_string()
    } else {
        ctx.summaries.join("；")
    };
    let payload_str = if ctx.trigger_payload.is_null() {
        String::new()
    } else {
        serde_json::to_string(&ctx.trigger_payload).unwrap_or_default()
    };
    tpl.replace("{{workflow_name}}", wf_name)
        .replace("{{trigger_source}}", trigger_source)
        .replace("{{summary}}", &summary)
        .replace("{{strm_created}}", &ctx.strm_created.to_string())
        .replace("{{strm_deleted}}", &ctx.strm_deleted.to_string())
        .replace("{{changed_count}}", &ctx.changed_count.to_string())
        .replace("{{dedupe_found}}", &ctx.dedupe_found.to_string())
        .replace("{{payload}}", &payload_str)
}

fn is_trigger_kind(kind: &str) -> bool {
    matches!(
        kind,
        "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event"
    )
}

fn eval_condition(cfg: &Value, ctx: &UpstreamContext) -> (bool, String) {
    let rule = cfg
        .get("rule")
        .and_then(|v| v.as_str())
        .unwrap_or("prev_has_changes");
    let threshold = cfg.get("threshold").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let keyword = cfg
        .get("keyword")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    match rule {
        "prev_has_changes" => {
            let hit = ctx.changed_count > 0 || ctx.strm_created > 0 || ctx.strm_deleted > 0;
            (
                hit,
                format!(
                    "上游变更检测: +{} / -{} (总变更 {}) -> {}",
                    ctx.strm_created,
                    ctx.strm_deleted,
                    ctx.changed_count,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "prev_strm_created_gte" => {
            let hit = ctx.strm_created >= threshold;
            (
                hit,
                format!(
                    "新建 STRM {} >= {} -> {}",
                    ctx.strm_created,
                    threshold,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "prev_errors_empty" => {
            let hit = ctx.ok;
            (
                hit,
                format!("上游全部成功: {}", if hit { "True" } else { "False" }),
            )
        }
        "prev_dedupe_found" => {
            let hit = ctx.dedupe_found >= threshold.max(1);
            (
                hit,
                format!(
                    "发现重名/空项 {} >= {} -> {}",
                    ctx.dedupe_found,
                    threshold.max(1),
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "payload_contains" => {
            let raw = serde_json::to_string(&ctx.trigger_payload).unwrap_or_default();
            let hit = !keyword.is_empty() && raw.to_lowercase().contains(&keyword.to_lowercase());
            (
                hit,
                format!(
                    "入参包含关键词 '{}' -> {}",
                    keyword,
                    if hit { "True" } else { "False" }
                ),
            )
        }
        "always_true" => (true, "恒为 True".to_string()),
        "always_false" => (false, "恒为 False".to_string()),
        _ => (false, format!("未知条件规则 '{}'", rule)),
    }
}

async fn execute_single_node(
    coord: SyncCoordinator,
    wf_name: String,
    trigger_source: String,
    node: WorkflowNode,
    ctx: UpstreamContext,
) -> NodeExecResult {
    let t0 = Instant::now();
    let cfg = &node.config;

    let res: Result<(String, Option<String>, usize, usize, usize, usize)> = async {
        match node.kind.as_str() {
            "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event" => {
                let detail = match node.kind.as_str() {
                    "trigger_cron" => format!(
                        "定时触发 ({})",
                        cfg.get("cron").and_then(|v| v.as_str()).unwrap_or("-")
                    ),
                    "trigger_webhook" => "外部 Webhook 接口触发".to_string(),
                    "trigger_event" => format!(
                        "内部事件触发 ({})",
                        cfg.get("event_type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("-")
                    ),
                    _ => "手动触发".to_string(),
                };
                Ok((detail, None, 0, 0, 0, 0))
            }

            "condition" => {
                let (passed, desc) = eval_condition(cfg, &ctx);
                let branch = if passed { "true" } else { "false" }.to_string();
                Ok((
                    desc,
                    Some(branch),
                    ctx.strm_created,
                    ctx.strm_deleted,
                    ctx.changed_count,
                    ctx.dedupe_found,
                ))
            }

            "delay" => {
                let secs = cfg
                    .get("seconds")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5)
                    .min(3600);
                if secs > 0 {
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                }
                Ok((
                    format!("已等待 {} 秒", secs),
                    None,
                    ctx.strm_created,
                    ctx.strm_deleted,
                    ctx.changed_count,
                    ctx.dedupe_found,
                ))
            }

            "merge" => Ok((
                format!(
                    "汇合完成：累计 +{} / -{} STRM，变更 {}",
                    ctx.strm_created, ctx.strm_deleted, ctx.changed_count
                ),
                None,
                ctx.strm_created,
                ctx.strm_deleted,
                ctx.changed_count,
                ctx.dedupe_found,
            )),

            "drive_pull_tree" => {
                let drive_id = cfg
                    .get("drive_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if drive_id.is_empty() {
                    Err(anyhow!("未配置目标网盘 drive_id"))
                } else {
                    match coord.pull_drive_full_tree(drive_id).await {
                        Ok(drv) => Ok((
                            format!(
                                "目录树拉取完成：{}（{} 节点）",
                                drv.drive_name, drv.total_nodes
                            ),
                            None,
                            0,
                            0,
                            0,
                            0,
                        )),
                        Err(e) => Err(e),
                    }
                }
            }

            "drive_incremental" => {
                let drive_id = cfg
                    .get("drive_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let dry_run = cfg
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if drive_id.is_empty() {
                    Err(anyhow!("未配置目标网盘 drive_id"))
                } else {
                    match coord
                        .run_drive_incremental_sync(drive_id, "WorkflowIncremental", dry_run)
                        .await
                    {
                        Ok(reps) => {
                            let c: usize = reps.iter().map(|r| r.strm_created).sum();
                            let d: usize = reps.iter().map(|r| r.strm_deleted).sum();
                            let m: usize = reps
                                .iter()
                                .map(|r| r.meta_downloaded + r.meta_deleted_or_gc + r.strm_updated)
                                .sum();
                            Ok((
                                format!(
                                    "网盘增量同步完成（{} 个任务）：+{} / -{} STRM{}",
                                    reps.len(),
                                    c,
                                    d,
                                    if dry_run { " [演练]" } else { "" }
                                ),
                                None,
                                c,
                                d,
                                c + d + m,
                                0,
                            ))
                        }
                        Err(e) => Err(e),
                    }
                }
            }

            "drive_dedupe" => {
                let drive_id = cfg
                    .get("drive_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if drive_id.is_empty() {
                    Err(anyhow!("未配置目标网盘 drive_id"))
                } else {
                    let policy = match cfg
                        .get("size_mismatch_policy")
                        .and_then(|v| v.as_str())
                        .unwrap_or("keep_largest")
                    {
                        "keep_newest_valid" => SizeMismatchPolicy::KeepNewestValid,
                        "smart_by_type" => SizeMismatchPolicy::SmartByType,
                        "rename_keep_all" => SizeMismatchPolicy::RenameKeepAll,
                        "skip" => SizeMismatchPolicy::Skip,
                        _ => SizeMismatchPolicy::KeepLargest,
                    };
                    let opts = DriveDedupeOptions {
                        dry_run: cfg.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true),
                        path_prefix: cfg
                            .get("path_prefix")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        merge_duplicate_dirs: cfg
                            .get("merge_duplicate_dirs")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true),
                        dedupe_identical_files: cfg
                            .get("dedupe_identical_files")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true),
                        size_mismatch_policy: policy,
                        clean_zero_byte_files: cfg
                            .get("clean_zero_byte_files")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true),
                        clean_empty_dirs: cfg
                            .get("clean_empty_dirs")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true),
                        write_pool_id: cfg
                            .get("write_pool_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        concurrency: cfg.get("concurrency").and_then(|v| v.as_u64()).unwrap_or(0)
                            as usize,
                        allow_over_cap: cfg
                            .get("allow_over_cap")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                    };
                    match coord.reconcile_drive_duplicates(drive_id, &opts).await {
                        Ok(rep) => {
                            let ops = rep.dirs_merged
                                + rep.identical_files_trashed
                                + rep.mismatch_files_trashed
                                + rep.mismatch_files_renamed
                                + rep.zero_byte_files_trashed
                                + rep.empty_dirs_trashed;
                            let found = ops + rep.mismatch_groups_skipped;
                            let summary = format!(
                                "{}整合：合并目录 {}，去重/冲突 {}/{}/{}，0B {}，空目录 {}",
                                if rep.dry_run { "[预览] " } else { "" },
                                rep.dirs_merged,
                                rep.identical_files_trashed,
                                rep.mismatch_files_trashed,
                                rep.mismatch_files_renamed,
                                rep.zero_byte_files_trashed,
                                rep.empty_dirs_trashed
                            );
                            if !rep.errors.is_empty() {
                                Err(anyhow!(
                                    "{}（错误 {} 条：{}）",
                                    summary,
                                    rep.errors.len(),
                                    rep.errors[0]
                                ))
                            } else {
                                Ok((summary, None, 0, 0, ops, found))
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
            }

            "task_sync" => {
                let task_id = cfg
                    .get("task_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let mode_str = cfg
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("full_tree");
                let dry_run = cfg
                    .get("dry_run")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if task_id.is_empty() {
                    Err(anyhow!("未配置同步任务 task_id"))
                } else {
                    let mode = match mode_str {
                        "full_local" => SyncTriggerMode::FullLocal,
                        "incremental_api" => SyncTriggerMode::IncrementalApi,
                        _ => SyncTriggerMode::FullTree,
                    };
                    if mode == SyncTriggerMode::IncrementalApi {
                        match coord.db.get_task(task_id)? {
                            Some(t) if !t.drive_id.is_empty() => {
                                let reps = coord
                                    .run_drive_incremental_sync(
                                        &t.drive_id,
                                        "WorkflowIncremental",
                                        dry_run,
                                    )
                                    .await?;
                                let matched = reps.into_iter().find(|r| r.task_id == t.id);
                                let (c, d, m) = matched
                                    .map(|r| {
                                        (
                                            r.strm_created,
                                            r.strm_deleted,
                                            r.meta_downloaded
                                                + r.meta_deleted_or_gc
                                                + r.strm_updated,
                                        )
                                    })
                                    .unwrap_or((0, 0, 0));
                                Ok((
                                    format!(
                                        "任务「{}」增量同步：+{} / -{} STRM{}",
                                        t.name,
                                        c,
                                        d,
                                        if dry_run { " [演练]" } else { "" }
                                    ),
                                    None,
                                    c,
                                    d,
                                    c + d + m,
                                    0,
                                ))
                            }
                            Some(_) => Err(anyhow!("该任务未绑定网盘，无法执行增量同步")),
                            None => Err(anyhow!("任务 '{}' 不存在", task_id)),
                        }
                    } else {
                        let dup_policy = match cfg
                            .get("duplicate_policy")
                            .and_then(|v| v.as_str())
                            .unwrap_or("skip")
                        {
                            "force_generate" => DuplicateStrmPolicy::ForceGenerate,
                            _ => DuplicateStrmPolicy::Skip,
                        };
                        let rep = coord
                            .run_task_full_sync_with_policy(
                                task_id, mode, false, dry_run, dup_policy,
                            )
                            .await?;
                        let changed = rep.strm_created
                            + rep.strm_deleted
                            + rep.strm_updated
                            + rep.meta_downloaded
                            + rep.meta_deleted_or_gc;
                        Ok((
                            format!(
                                "任务「{}」{}：+{} / -{} STRM{}{}",
                                rep.task_name,
                                if mode == SyncTriggerMode::FullLocal {
                                    "扫本地"
                                } else {
                                    "树同步"
                                },
                                rep.strm_created,
                                rep.strm_deleted,
                                if rep.duplicate_conflicts_skipped > 0 {
                                    format!("（跳过重名冲突 {}）", rep.duplicate_conflicts_skipped)
                                } else {
                                    String::new()
                                },
                                if dry_run { " [演练]" } else { "" }
                            ),
                            None,
                            rep.strm_created,
                            rep.strm_deleted,
                            changed,
                            rep.duplicate_conflicts_skipped,
                        ))
                    }
                }
            }

            "rclone_refresh" => {
                let cfg_app = coord.db.load_config()?;
                let path = cfg
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let logs = if path.is_empty() {
                    let mut results = Vec::new();
                    for rc in cfg_app.rclone_targets.iter().filter(|r| r.enabled) {
                        match coord.dispatcher.test_or_full_refresh_rclone(rc, true).await {
                            Ok(m) => results.push(m),
                            Err(e) => results.push(format!("Rclone [{}] 失败: {}", rc.name, e)),
                        }
                    }
                    results
                } else {
                    let hints = vec![RcloneRefreshHint {
                        path: path.clone(),
                        is_dir: true,
                        is_deleted: false,
                    }];
                    coord
                        .dispatcher
                        .notify_rclone(
                            &cfg_app.rclone_shared_mappings,
                            &cfg_app.rclone_targets,
                            &hints,
                            true,
                        )
                        .await
                };
                Ok((
                    if logs.is_empty() {
                        "未配置已启用的 Rclone 目标".to_string()
                    } else {
                        logs.join("；")
                    },
                    None,
                    0,
                    0,
                    0,
                    0,
                ))
            }

            "emby_refresh" => {
                let cfg_app = coord.db.load_config()?;
                let server_id = cfg
                    .get("server_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let target_path = cfg
                    .get("target_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let replace_meta = cfg
                    .get("replace_all_metadata")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let replace_img = cfg
                    .get("replace_all_images")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if target_path.is_empty() {
                    Err(anyhow!("未配置 Emby 刷新目标路径"))
                } else {
                    let out = coord
                        .dispatcher
                        .manual_force_refresh_emby(
                            &cfg_app.emby_servers,
                            if server_id.is_empty() {
                                None
                            } else {
                                Some(server_id)
                            },
                            target_path,
                            replace_meta,
                            replace_img,
                        )
                        .await?;
                    Ok((out.join("；"), None, 0, 0, 0, 0))
                }
            }

            "notify_message" => {
                let cfg_app = coord.db.load_config()?;
                let raw_title = cfg
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("StrmFlow 工作流通知：{{workflow_name}}");
                let raw_body = cfg
                    .get("body")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("工作流「{{workflow_name}}」执行摘要：{{summary}}");
                let title = render_template(raw_title, &wf_name, &trigger_source, &ctx);
                let body = render_template(raw_body, &wf_name, &trigger_source, &ctx);
                let res_logs = coord
                    .dispatcher
                    .broadcast_notification(
                        &cfg_app,
                        &coord.gdrive.get_client(),
                        "sync_task",
                        &title,
                        &body,
                    )
                    .await;
                Ok((
                    if res_logs.is_empty() {
                        format!("已发送通知（无启用推送渠道）：{}", title)
                    } else {
                        res_logs.join("；")
                    },
                    None,
                    0,
                    0,
                    0,
                    0,
                ))
            }

            "http_request" => {
                let url = cfg.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                let method = cfg
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("POST")
                    .to_uppercase();
                if url.is_empty() {
                    Err(anyhow!("未配置 HTTP 请求 URL"))
                } else if let Err(e) = coord.dispatcher.validate_outbound_url(url) {
                    Err(e)
                } else {
                    let raw_body = cfg.get("body").and_then(|v| v.as_str()).unwrap_or("");
                    let rendered_body = render_template(raw_body, &wf_name, &trigger_source, &ctx);
                    let client = &coord.dispatcher.lan_client;
                    let mut req = match method.as_str() {
                        "GET" => client.get(url),
                        "PUT" => client.put(url),
                        "DELETE" => client.delete(url),
                        _ => client.post(url),
                    };
                    if let Some(hdrs) = cfg.get("headers").and_then(|v| v.as_object()) {
                        for (k, v) in hdrs {
                            if let Some(vs) = v.as_str() {
                                req = req.header(k.as_str(), vs);
                            }
                        }
                    }
                    if method != "GET" && !rendered_body.trim().is_empty() {
                        req = req
                            .header("Content-Type", "application/json")
                            .body(rendered_body);
                    }
                    let resp = req.send().await?;
                    let code = resp.status();
                    let txt = resp.text().await.unwrap_or_default();
                    if !code.is_success() {
                        tracing::warn!(
                            method = %method,
                            url = %url,
                            status = code.as_u16(),
                            body_snippet = %truncate_body_for_log(&txt, 256),
                            "Workflow http_request received non-success status"
                        );
                        Err(anyhow!(
                            "HTTP {} {} 返回 HTTP {}",
                            method,
                            url,
                            code.as_u16()
                        ))
                    } else {
                        Ok((
                            format!("HTTP {} {} -> {}", method, url, code.as_u16()),
                            None,
                            0,
                            0,
                            0,
                            0,
                        ))
                    }
                }
            }

            other => Err(anyhow!("不支持的工作流节点类型 '{}'", other)),
        }
    }
    .await;

    let dur = t0.elapsed().as_millis();
    match res {
        Ok((summary, branch, created, deleted, changed, dedupe_found)) => NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node.id,
                label: node.label,
                kind: node.kind,
                status: "success".to_string(),
                duration_ms: dur,
                summary,
                error: None,
                branch_taken: branch,
                strm_created: created,
                strm_deleted: deleted,
                changed_count: changed,
            },
            dedupe_found,
        },
        Err(e) => NodeExecResult {
            run: WorkflowNodeRun {
                node_id: node.id,
                label: node.label,
                kind: node.kind,
                status: "failed".to_string(),
                duration_ms: dur,
                summary: format!("执行失败: {}", e),
                error: Some(e.to_string()),
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            },
            dedupe_found: 0,
        },
    }
}

pub async fn execute_workflow(
    coord: &SyncCoordinator,
    wf: &WorkflowDefinition,
    trigger_source: &str,
    entry_node_ids: Vec<String>,
    trigger_payload: Value,
) -> Result<WorkflowRunRecord> {
    validate_workflow_dag(wf)?;

    // Prevent same workflow from re-entering itself concurrently via internal events
    if !coord.try_mark_workflow_running(&wf.id) {
        bail!("工作流 '{}' 正在运行中，已跳过重复触发", wf.name);
    }
    struct WfRunGuard<'a> {
        coord: &'a SyncCoordinator,
        wf_id: String,
    }
    impl<'a> Drop for WfRunGuard<'a> {
        fn drop(&mut self) {
            self.coord.unmark_workflow_running(&self.wf_id);
        }
    }
    let _wf_guard = WfRunGuard {
        coord,
        wf_id: wf.id.clone(),
    };

    let job_guard = coord.begin_job(
        "workflow",
        &wf.id,
        &wf.name,
        "工作流执行",
        &format!("触发来源：{}", trigger_source),
    );
    let job_id = job_guard.id().to_string();

    coord.emit_log(
        "INFO",
        "Workflow",
        format!("工作流 '{}' 开始执行（来源：{}）", wf.name, trigger_source),
    );

    let started_at = Utc::now();
    let t0 = Instant::now();

    let node_map: HashMap<String, WorkflowNode> = wf
        .nodes
        .iter()
        .cloned()
        .map(|n| (n.id.clone(), n))
        .collect();
    let mut incoming: HashMap<String, Vec<WorkflowEdge>> = HashMap::new();
    let mut outgoing: HashMap<String, Vec<WorkflowEdge>> = HashMap::new();
    for e in &wf.edges {
        incoming
            .entry(e.target.clone())
            .or_default()
            .push(e.clone());
        outgoing
            .entry(e.source.clone())
            .or_default()
            .push(e.clone());
    }

    // Determine entry nodes
    let mut entries: Vec<String> = entry_node_ids
        .into_iter()
        .filter(|id| node_map.contains_key(id))
        .collect();
    if entries.is_empty() {
        entries = wf
            .nodes
            .iter()
            .filter(|n| n.kind == "trigger_manual")
            .map(|n| n.id.clone())
            .collect();
    }
    if entries.is_empty() {
        entries = wf
            .nodes
            .iter()
            .filter(|n| incoming.get(&n.id).map(|v| v.is_empty()).unwrap_or(true))
            .map(|n| n.id.clone())
            .collect();
    }

    // Compute reachable subgraph from entries
    let mut reachable: HashSet<String> = HashSet::new();
    let mut bfs: VecDeque<String> = entries.iter().cloned().collect();
    while let Some(u) = bfs.pop_front() {
        if !reachable.insert(u.clone()) {
            continue;
        }
        if let Some(outs) = outgoing.get(&u) {
            for e in outs {
                bfs.push_back(e.target.clone());
            }
        }
    }

    let mut edge_states: HashMap<String, EdgeState> = wf
        .edges
        .iter()
        .map(|e| {
            let st = if reachable.contains(&e.source) {
                EdgeState::Pending
            } else {
                EdgeState::Inactive
            };
            (e.id.clone(), st)
        })
        .collect();

    let mut done_nodes: HashSet<String> = HashSet::new();
    let mut results_by_node: HashMap<String, NodeExecResult> = HashMap::new();
    let mut ordered_runs: Vec<WorkflowNodeRun> = Vec::new();
    let entry_set: HashSet<String> = entries.iter().cloned().collect();

    // Mark unreachable nodes as skipped upfront
    for n in &wf.nodes {
        if !reachable.contains(&n.id) {
            done_nodes.insert(n.id.clone());
            ordered_runs.push(WorkflowNodeRun {
                node_id: n.id.clone(),
                label: n.label.clone(),
                kind: n.kind.clone(),
                status: "skipped".to_string(),
                duration_ms: 0,
                summary: "不在本次触发分支路径上".to_string(),
                error: None,
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            });
        }
    }

    let total_reachable = reachable.len();
    let mut completed_reachable = 0usize;

    loop {
        let mut ready_wave: Vec<(WorkflowNode, UpstreamContext)> = Vec::new();
        let mut newly_skipped: Vec<WorkflowNode> = Vec::new();

        for n in &wf.nodes {
            if done_nodes.contains(&n.id) {
                continue;
            }
            let inc = incoming.get(&n.id).cloned().unwrap_or_default();
            if entry_set.contains(&n.id) {
                ready_wave.push((
                    n.clone(),
                    UpstreamContext {
                        ok: true,
                        trigger_payload: trigger_payload.clone(),
                        ..Default::default()
                    },
                ));
                continue;
            }
            let all_resolved = inc
                .iter()
                .all(|e| edge_states.get(&e.id).copied() != Some(EdgeState::Pending));
            if !all_resolved {
                continue;
            }
            let active_parents: Vec<&WorkflowEdge> = inc
                .iter()
                .filter(|e| edge_states.get(&e.id).copied() == Some(EdgeState::Active))
                .collect();

            if active_parents.is_empty() {
                newly_skipped.push(n.clone());
            } else {
                let mut ctx = UpstreamContext {
                    ok: true,
                    trigger_payload: trigger_payload.clone(),
                    ..Default::default()
                };
                for pe in active_parents {
                    if let Some(pr) = results_by_node.get(&pe.source) {
                        if pr.run.status == "failed" {
                            ctx.ok = false;
                        }
                        ctx.strm_created += pr.run.strm_created;
                        ctx.strm_deleted += pr.run.strm_deleted;
                        ctx.changed_count += pr.run.changed_count;
                        ctx.dedupe_found += pr.dedupe_found;
                        if !pr.run.summary.is_empty() && !is_trigger_kind(&pr.run.kind) {
                            ctx.summaries
                                .push(format!("{}: {}", pr.run.label, pr.run.summary));
                        }
                    }
                }
                ready_wave.push((n.clone(), ctx));
            }
        }

        for sn in &newly_skipped {
            done_nodes.insert(sn.id.clone());
            completed_reachable += 1;
            if let Some(outs) = outgoing.get(&sn.id) {
                for e in outs {
                    edge_states.insert(e.id.clone(), EdgeState::Inactive);
                }
            }
            ordered_runs.push(WorkflowNodeRun {
                node_id: sn.id.clone(),
                label: sn.label.clone(),
                kind: sn.kind.clone(),
                status: "skipped".to_string(),
                duration_ms: 0,
                summary: "上游条件未命中或已中止".to_string(),
                error: None,
                branch_taken: None,
                strm_created: 0,
                strm_deleted: 0,
                changed_count: 0,
            });
        }

        if ready_wave.is_empty() {
            if newly_skipped.is_empty() {
                break;
            }
            continue;
        }

        let wave_labels: Vec<String> = ready_wave.iter().map(|(n, _)| n.label.clone()).collect();
        coord.update_job_progress(
            &job_id,
            format!("正在执行：{}", wave_labels.join(" / ")),
            completed_reachable,
            Some(total_reachable),
        );

        // Execute ready wave concurrently!
        let futs = ready_wave.into_iter().map(|(node, ctx)| {
            let c = coord.clone();
            let wn = wf.name.clone();
            let ts = trigger_source.to_string();
            async move {
                let policy = node.on_error;
                let res = execute_single_node(c, wn, ts, node, ctx).await;
                (res, policy)
            }
        });
        let wave_results = join_all(futs).await;

        for (res, on_error) in wave_results {
            let nid = res.run.node_id.clone();
            done_nodes.insert(nid.clone());
            completed_reachable += 1;

            if let Some(outs) = outgoing.get(&nid) {
                for e in outs {
                    let st = if res.run.status == "failed" && on_error == WorkflowErrorPolicy::Stop
                    {
                        EdgeState::Inactive
                    } else if res.run.kind == "condition" {
                        let branch = res.run.branch_taken.as_deref().unwrap_or("false");
                        if e.source_port == branch || e.source_port == "out" {
                            EdgeState::Active
                        } else {
                            EdgeState::Inactive
                        }
                    } else {
                        EdgeState::Active
                    };
                    edge_states.insert(e.id.clone(), st);
                }
            }
            ordered_runs.push(res.run.clone());
            results_by_node.insert(nid, res);
        }
    }

    let failed_cnt = ordered_runs.iter().filter(|r| r.status == "failed").count();
    let success_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "success")
        .count();
    let skipped_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "skipped")
        .count();

    let status = if failed_cnt == 0 {
        "success".to_string()
    } else if success_cnt > 0 {
        "partial".to_string()
    } else {
        "failed".to_string()
    };
    let duration_ms = t0.elapsed().as_millis();
    let summary = format!(
        "成功 {} / 失败 {} / 跳过 {}（{}ms）",
        success_cnt, failed_cnt, skipped_cnt, duration_ms
    );

    let record = WorkflowRunRecord {
        id: Uuid::new_v4().to_string(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: trigger_source.to_string(),
        status: status.clone(),
        started_at,
        duration_ms,
        node_runs: ordered_runs,
        summary: summary.clone(),
    };

    let _ = coord.db.append_workflow_run(&record);
    if let Ok(Some(mut saved_wf)) = coord.db.get_workflow(&wf.id) {
        saved_wf.last_run_at = Some(Utc::now());
        saved_wf.last_status = format!("{}: {}", status, summary);
        let _ = coord.db.upsert_workflow(&saved_wf);
    }

    coord.emit_log(
        if failed_cnt == 0 { "SUCCESS" } else { "WARN" },
        "Workflow",
        format!("工作流 '{}' 执行结束：{}", wf.name, summary),
    );

    Ok(record)
}

/// Dispatches an internal event to all enabled workflows containing a matching `trigger_event` node.
/// Runs asynchronously and skips workflows that are already running to avoid recursion loops.
pub fn dispatch_internal_event(
    coord: SyncCoordinator,
    event_type: &str,
    drive_id: Option<String>,
    task_id: Option<String>,
    payload: Value,
) {
    let et = event_type.to_string();
    tokio::spawn(async move {
        let Ok(workflows) = coord.db.list_workflows() else {
            return;
        };
        for wf in workflows.into_iter().filter(|w| w.enabled) {
            let matching_nodes: Vec<String> = wf
                .nodes
                .iter()
                .filter(|n| {
                    if n.kind != "trigger_event" {
                        return false;
                    }
                    let cfg_et = n
                        .config
                        .get("event_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if cfg_et != et {
                        return false;
                    }
                    if let Some(ref did) = drive_id {
                        let filter_d = n
                            .config
                            .get("drive_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if !filter_d.is_empty() && filter_d != did {
                            return false;
                        }
                    }
                    if let Some(ref tid) = task_id {
                        let filter_t = n
                            .config
                            .get("task_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if !filter_t.is_empty() && filter_t != tid {
                            return false;
                        }
                    }
                    true
                })
                .map(|n| n.id.clone())
                .collect();

            if !matching_nodes.is_empty() {
                let c = coord.clone();
                let trigger_label = format!("Event:{}", et);
                let pl = payload.clone();
                tokio::spawn(async move {
                    let _ = execute_workflow(&c, &wf, &trigger_label, matching_nodes, pl).await;
                });
            }
        }
    });
}

/// Checks enabled Cron trigger nodes against current local minute, firing each matching node at most once per minute.
pub fn tick_cron_workflows(coord: &SyncCoordinator, fired_minutes: &mut HashMap<String, String>) {
    let now_local = Local::now();
    let minute_key = now_local.format("%Y-%m-%d %H:%M").to_string();
    let Ok(workflows) = coord.db.list_workflows() else {
        return;
    };

    for wf in workflows.into_iter().filter(|w| w.enabled) {
        let mut due_nodes: Vec<String> = Vec::new();
        for n in &wf.nodes {
            if n.kind != "trigger_cron" {
                continue;
            }
            let expr = n
                .config
                .get("cron")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if expr.is_empty() {
                continue;
            }
            let dedup_key = format!("{}:{}", wf.id, n.id);
            if fired_minutes.get(&dedup_key).map(|s| s.as_str()) == Some(minute_key.as_str()) {
                continue;
            }
            if cron_matches_local(expr, &now_local).unwrap_or(false) {
                fired_minutes.insert(dedup_key, minute_key.clone());
                due_nodes.push(n.id.clone());
            }
        }
        if !due_nodes.is_empty() {
            let c = coord.clone();
            let mk = minute_key.clone();
            tokio::spawn(async move {
                let _ = execute_workflow(
                    &c,
                    &wf,
                    "CronSchedule",
                    due_nodes,
                    json!({ "scheduled_minute": mk }),
                )
                .await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use chrono::TimeZone;

    #[test]
    fn test_cron_parser_and_matching() {
        assert!(validate_cron_expr("0 3 * * *").is_ok());
        assert!(validate_cron_expr("*/15 0-6 * * 1-5").is_ok());
        assert!(validate_cron_expr("bad cron").is_err());

        let dt = Local.with_ymd_and_hms(2026, 12, 6, 3, 0, 0).unwrap(); // Sunday 03:00
        assert!(cron_matches_local("0 3 * * *", &dt).unwrap());
        assert!(cron_matches_local("0 3 * * 0", &dt).unwrap());
        assert!(cron_matches_local("0 3 * * 7", &dt).unwrap());
        assert!(!cron_matches_local("0 4 * * *", &dt).unwrap());
        assert!(!cron_matches_local("0 3 * * 1-5", &dt).unwrap());
    }

    #[test]
    fn test_dag_cycle_detection() {
        let mk_node = |id: &str| WorkflowNode {
            id: id.into(),
            kind: "delay".into(),
            label: id.into(),
            x: 0.0,
            y: 0.0,
            config: json!({"seconds": 0}),
            on_error: WorkflowErrorPolicy::Stop,
        };
        let cyclic = WorkflowDefinition {
            id: "w1".into(),
            name: "Cyclic".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "tok".into(),
            nodes: vec![mk_node("a"), mk_node("b")],
            edges: vec![
                WorkflowEdge {
                    id: "e1".into(),
                    source: "a".into(),
                    source_port: "out".into(),
                    target: "b".into(),
                },
                WorkflowEdge {
                    id: "e2".into(),
                    source: "b".into(),
                    source_port: "out".into(),
                    target: "a".into(),
                },
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        assert!(validate_workflow_dag(&cyclic).is_err());
    }

    #[tokio::test]
    async fn test_dag_conditional_branching_and_parallel_merge() {
        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_wf_test_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        // Graph:
        // trigger_webhook -> condition(payload_contains "anime")
        //   true  -> branch_a (delay 0) -> merge
        //   true  -> branch_b (delay 0) -> merge
        //   false -> branch_false (delay 0)
        let wf = WorkflowDefinition {
            id: "wf_dag_1".into(),
            name: "Conditional + Parallel".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "secret".into(),
            nodes: vec![
                WorkflowNode {
                    id: "trig".into(),
                    kind: "trigger_webhook".into(),
                    label: "Webhook".into(),
                    x: 0.0,
                    y: 0.0,
                    config: json!({}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "cond".into(),
                    kind: "condition".into(),
                    label: "Check Anime".into(),
                    x: 200.0,
                    y: 0.0,
                    config: json!({"rule": "payload_contains", "keyword": "anime"}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "pa".into(),
                    kind: "delay".into(),
                    label: "Parallel A".into(),
                    x: 400.0,
                    y: -60.0,
                    config: json!({"seconds": 0}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "pb".into(),
                    kind: "delay".into(),
                    label: "Parallel B".into(),
                    x: 400.0,
                    y: 60.0,
                    config: json!({"seconds": 0}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "pf".into(),
                    kind: "delay".into(),
                    label: "False Path".into(),
                    x: 400.0,
                    y: 180.0,
                    config: json!({"seconds": 0}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "mrg".into(),
                    kind: "merge".into(),
                    label: "Merge".into(),
                    x: 650.0,
                    y: 0.0,
                    config: json!({}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
            ],
            edges: vec![
                WorkflowEdge {
                    id: "e1".into(),
                    source: "trig".into(),
                    source_port: "out".into(),
                    target: "cond".into(),
                },
                WorkflowEdge {
                    id: "e2".into(),
                    source: "cond".into(),
                    source_port: "true".into(),
                    target: "pa".into(),
                },
                WorkflowEdge {
                    id: "e3".into(),
                    source: "cond".into(),
                    source_port: "true".into(),
                    target: "pb".into(),
                },
                WorkflowEdge {
                    id: "e4".into(),
                    source: "cond".into(),
                    source_port: "false".into(),
                    target: "pf".into(),
                },
                WorkflowEdge {
                    id: "e5".into(),
                    source: "pa".into(),
                    source_port: "out".into(),
                    target: "mrg".into(),
                },
                WorkflowEdge {
                    id: "e6".into(),
                    source: "pb".into(),
                    source_port: "out".into(),
                    target: "mrg".into(),
                },
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_workflow(&wf).unwrap();

        let rec = execute_workflow(
            &coord,
            &wf,
            "WebhookTest",
            vec!["trig".into()],
            json!({"library": "new anime"}),
        )
        .await
        .unwrap();

        assert_eq!(rec.status, "success");
        let st_of = |id: &str| {
            rec.node_runs
                .iter()
                .find(|r| r.node_id == id)
                .map(|r| r.status.as_str())
                .unwrap()
        };
        assert_eq!(st_of("trig"), "success");
        assert_eq!(st_of("cond"), "success");
        assert_eq!(st_of("pa"), "success");
        assert_eq!(st_of("pb"), "success");
        assert_eq!(st_of("mrg"), "success");
        assert_eq!(st_of("pf"), "skipped");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_dispatch_internal_event_skips_duplicate_running_workflow() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow_wf_event_skip_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let wf = WorkflowDefinition {
            id: "wf_event_skip".into(),
            name: "EventSkipWf".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "tok".into(),
            nodes: vec![
                WorkflowNode {
                    id: "ev_trig".into(),
                    kind: "trigger_event".into(),
                    label: "Event Trigger".into(),
                    x: 0.0,
                    y: 0.0,
                    config: json!({
                        "event_type": "sync_completed",
                        "drive_id": "drv_wf_skip"
                    }),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "noop_delay".into(),
                    kind: "delay".into(),
                    label: "Zero Delay".into(),
                    x: 200.0,
                    y: 0.0,
                    config: json!({"seconds": 0}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
            ],
            edges: vec![WorkflowEdge {
                id: "e1".into(),
                source: "ev_trig".into(),
                source_port: "out".into(),
                target: "noop_delay".into(),
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_workflow(&wf).unwrap();

        // 1. While the workflow is already marked running, dispatch_internal_event must skip it.
        assert!(coord.try_mark_workflow_running(&wf.id));
        let mut log_rx = coord.log_tx.subscribe();

        dispatch_internal_event(
            coord.clone(),
            "sync_completed",
            Some("drv_wf_skip".into()),
            None,
            json!({"attempt": 1}),
        );

        // Direct concurrent execution must also fail-fast with duplicate-run error.
        let dup_err = execute_workflow(
            &coord,
            &wf,
            "DirectDupTest",
            vec!["ev_trig".into()],
            json!({}),
        )
        .await
        .unwrap_err();
        assert!(dup_err.to_string().contains("正在运行中"));

        // Ensure the detached dispatch_internal_event task had a chance to run and did not record a run.
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            db.list_workflow_runs(&wf.id, 10).unwrap().is_empty(),
            "duplicate dispatch_internal_event while workflow is running must be skipped"
        );

        // 2. Once unmarked, dispatch_internal_event executes the workflow cleanly once.
        coord.unmark_workflow_running(&wf.id);
        dispatch_internal_event(
            coord.clone(),
            "sync_completed",
            Some("drv_wf_skip".into()),
            None,
            json!({"attempt": 2}),
        );

        // Deterministically wait for the completion log event emitted by execute_workflow.
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match log_rx.recv().await {
                    Ok(ev)
                        if ev.scope == "Workflow"
                            && ev.message.contains("EventSkipWf")
                            && ev.message.contains("执行结束") =>
                    {
                        break;
                    }
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        panic!("log channel closed unexpectedly")
                    }
                }
            }
        })
        .await
        .expect("workflow dispatched via dispatch_internal_event must complete");

        let runs = db.list_workflow_runs(&wf.id, 10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "success");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_workflow_http_request_blocks_ssrf_and_sanitizes_upstream_errors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = listener.accept().await {
                    hits_clone.fetch_add(1, Ordering::SeqCst);
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let body = "TOP_SECRET_WORKFLOW_UPSTREAM_BODY_7777";
                    let resp = format!(
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        let tmp_dir = std::env::temp_dir().join(format!("strmflow_wf_ssrf_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("wf.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
        let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let wf = WorkflowDefinition {
            id: "wf-http-ssrf".into(),
            name: "HTTP SSRF Test".into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                WorkflowNode {
                    id: "trig".into(),
                    kind: "trigger_manual".into(),
                    label: "Manual".into(),
                    x: 0.0,
                    y: 0.0,
                    config: json!({}),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "req".into(),
                    kind: "http_request".into(),
                    label: "HTTP Request".into(),
                    x: 200.0,
                    y: 0.0,
                    config: json!({
                        "url": format!("http://127.0.0.1:{}/probe", addr.port()),
                        "method": "GET"
                    }),
                    on_error: WorkflowErrorPolicy::Stop,
                },
            ],
            edges: vec![WorkflowEdge {
                id: "e1".into(),
                source: "trig".into(),
                source_port: "out".into(),
                target: "req".into(),
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_workflow(&wf).unwrap();

        // 1. Strict policy rejects loopback before connecting
        let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
            .await
            .unwrap();
        let req_run1 = rec.node_runs.iter().find(|r| r.node_id == "req").unwrap();
        assert_eq!(req_run1.status, "failed");
        assert!(req_run1
            .error
            .as_deref()
            .unwrap_or("")
            .contains("disallowed"));
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "workflow http_request must not connect to blocked loopback URL in strict mode"
        );

        // 2. In default self-hosted mode (or when allowlisted), non-2xx error must NOT leak upstream response body
        coord.dispatcher.update_outbound_policy(false, &[]);
        let rec2 = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
            .await
            .unwrap();
        assert!(hits.load(Ordering::SeqCst) >= 1);
        let req_run = rec2.node_runs.iter().find(|r| r.node_id == "req").unwrap();
        assert_eq!(req_run.status, "failed");
        let err_msg = req_run.error.as_deref().unwrap_or("");
        assert!(err_msg.contains("502"));
        assert!(!err_msg.contains("TOP_SECRET_WORKFLOW_UPSTREAM_BODY_7777"));

        server.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
