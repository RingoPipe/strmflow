use super::context::UpstreamContext;
use serde_json::Value;

pub(crate) fn eval_condition(cfg: &Value, ctx: &UpstreamContext) -> (bool, String) {
    let rule = cfg
        .get("rule")
        .and_then(|v| v.as_str())
        .unwrap_or("prev_has_changes");
    let threshold = cfg
        .get("threshold")
        .and_then(|v| v.as_u64())
        .map(|v| usize::try_from(v).unwrap_or(usize::MAX))
        .unwrap_or(1);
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
            let hit = if keyword.is_empty() || ctx.trigger_payload.is_null() {
                false
            } else {
                let raw = serde_json::to_string(&ctx.trigger_payload).unwrap_or_default();
                raw.to_lowercase().contains(&keyword.to_lowercase())
            };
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
