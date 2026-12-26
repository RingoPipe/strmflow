use super::context::UpstreamContext;
use std::fmt::Write;

pub(crate) const MAX_RENDERED_TEMPLATE_BYTES: usize = 256 * 1024;
const TRUNCATED_SUFFIX: &str = "...(truncated)";

fn push_bounded(out: &mut String, piece: &str) -> bool {
    if out.len().saturating_add(piece.len()) <= MAX_RENDERED_TEMPLATE_BYTES {
        out.push_str(piece);
        return false;
    }
    let remaining = MAX_RENDERED_TEMPLATE_BYTES.saturating_sub(out.len());
    if remaining > 0 {
        let mut cutoff = remaining.min(piece.len());
        while cutoff > 0 && !piece.is_char_boundary(cutoff) {
            cutoff -= 1;
        }
        out.push_str(&piece[..cutoff]);
    }
    out.push_str(TRUNCATED_SUFFIX);
    true
}

pub(crate) fn render_template(
    tpl: &str,
    wf_name: &str,
    trigger_source: &str,
    ctx: &UpstreamContext,
) -> String {
    let mut out = String::with_capacity(tpl.len().min(MAX_RENDERED_TEMPLATE_BYTES));
    let mut summary_cache: Option<String> = None;
    let mut payload_cache: Option<String> = None;
    let mut num_buf = String::with_capacity(24);
    let mut rest = tpl;

    while let Some(start) = rest.find("{{") {
        if push_bounded(&mut out, &rest[..start]) {
            return out;
        }
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            let _ = push_bounded(&mut out, &rest[start..]);
            return out;
        };

        let inner = &after_open[..end];
        if inner.starts_with('{') {
            if push_bounded(&mut out, "{") {
                return out;
            }
            rest = &rest[start + 1..];
            continue;
        }
        if let Some(nested) = inner.find("{{") {
            if push_bounded(&mut out, &rest[start..start + 2 + nested]) {
                return out;
            }
            rest = &rest[start + 2 + nested..];
            continue;
        }

        let truncated = match inner {
            "workflow_name" => push_bounded(&mut out, wf_name),
            "trigger_source" => push_bounded(&mut out, trigger_source),
            "summary" => {
                let summary = summary_cache.get_or_insert_with(|| {
                    if ctx.summaries.is_empty() {
                        "上游已完成".to_string()
                    } else {
                        ctx.summaries.join("；")
                    }
                });
                push_bounded(&mut out, summary)
            }
            "strm_created" => {
                num_buf.clear();
                let _ = write!(num_buf, "{}", ctx.strm_created);
                push_bounded(&mut out, &num_buf)
            }
            "strm_deleted" => {
                num_buf.clear();
                let _ = write!(num_buf, "{}", ctx.strm_deleted);
                push_bounded(&mut out, &num_buf)
            }
            "changed_count" => {
                num_buf.clear();
                let _ = write!(num_buf, "{}", ctx.changed_count);
                push_bounded(&mut out, &num_buf)
            }
            "dedupe_found" => {
                num_buf.clear();
                let _ = write!(num_buf, "{}", ctx.dedupe_found);
                push_bounded(&mut out, &num_buf)
            }
            "payload" => {
                let payload_str = payload_cache.get_or_insert_with(|| {
                    if ctx.trigger_payload.is_null() {
                        String::new()
                    } else {
                        serde_json::to_string(&ctx.trigger_payload).unwrap_or_default()
                    }
                });
                push_bounded(&mut out, payload_str)
            }
            _ => push_bounded(&mut out, &rest[start..start + 2 + end + 2]),
        };
        if truncated {
            return out;
        }
        rest = &after_open[end + 2..];
    }

    let _ = push_bounded(&mut out, rest);
    out
}
