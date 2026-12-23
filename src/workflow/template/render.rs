use super::context::UpstreamContext;

pub(crate) fn render_template(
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
