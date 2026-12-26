use super::context::UpstreamContext;
use std::fmt::Write;

pub(crate) fn render_template(
    tpl: &str,
    wf_name: &str,
    trigger_source: &str,
    ctx: &UpstreamContext,
) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut summary_cache: Option<String> = None;
    let mut payload_cache: Option<String> = None;
    let mut rest = tpl;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };

        let inner = &after_open[..end];
        if inner.starts_with('{') {
            out.push('{');
            rest = &rest[start + 1..];
            continue;
        }
        if let Some(nested) = inner.find("{{") {
            out.push_str(&rest[start..start + 2 + nested]);
            rest = &rest[start + 2 + nested..];
            continue;
        }

        match inner {
            "workflow_name" => out.push_str(wf_name),
            "trigger_source" => out.push_str(trigger_source),
            "summary" => {
                let summary = summary_cache.get_or_insert_with(|| {
                    if ctx.summaries.is_empty() {
                        "上游已完成".to_string()
                    } else {
                        ctx.summaries.join("；")
                    }
                });
                out.push_str(summary);
            }
            "strm_created" => {
                let _ = write!(out, "{}", ctx.strm_created);
            }
            "strm_deleted" => {
                let _ = write!(out, "{}", ctx.strm_deleted);
            }
            "changed_count" => {
                let _ = write!(out, "{}", ctx.changed_count);
            }
            "dedupe_found" => {
                let _ = write!(out, "{}", ctx.dedupe_found);
            }
            "payload" => {
                let payload_str = payload_cache.get_or_insert_with(|| {
                    if ctx.trigger_payload.is_null() {
                        String::new()
                    } else {
                        serde_json::to_string(&ctx.trigger_payload).unwrap_or_default()
                    }
                });
                out.push_str(payload_str);
            }
            _ => {
                out.push_str(&rest[start..start + 2 + end + 2]);
            }
        }
        rest = &after_open[end + 2..];
    }

    out.push_str(rest);
    out
}
