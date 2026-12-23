#[derive(Debug, Clone)]
pub(in super::super) enum TemplateNode {
    Literal(String),
    Var(String),
    Conditional {
        branches: Vec<Vec<TemplateNode>>,
        has_else: bool,
    },
}

pub(super) fn strip_jinja_trim_markers(inner: &str) -> &str {
    let inner = inner.strip_prefix('-').unwrap_or(inner);
    let inner = inner.strip_suffix('-').unwrap_or(inner);
    inner.trim()
}
