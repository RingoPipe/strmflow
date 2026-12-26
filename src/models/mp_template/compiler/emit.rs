use super::super::ast::{canonical_var_key, TemplateNode};
use super::patterns::{is_auto_optional_slot, is_pure_separator_literal, pattern_for_var};
use std::collections::HashMap;

fn emit_var_pattern(
    canon: &'static str,
    last_char: Option<char>,
    group_counts: &mut HashMap<&'static str, usize>,
    out: &mut String,
) {
    let pat = pattern_for_var(canon, last_char);
    if canon != "ignored" {
        let count = group_counts.entry(canon).or_insert(0);
        let idx = *count;
        *count += 1;
        if idx == 0 {
            out.push_str(&format!("(?P<{}>{})", canon, pat));
        } else {
            out.push_str(&format!("(?P<{}__{}>{})", canon, idx, pat));
        }
    } else {
        out.push_str(&format!("(?:{})", pat));
    }
}

pub(super) fn emit_nodes(
    nodes: &[TemplateNode],
    group_counts: &mut HashMap<&'static str, usize>,
    out: &mut String,
    last_char: &mut Option<char>,
    inside_optional: bool,
) {
    let mut i = 0usize;
    while i < nodes.len() {
        // When a non-anchor metadata slot is preceded by a pure separator literal (`.`, `-`, ` `)
        // outside `{% if %}`, automatically make `<sep><slot>` optional so filenames missing that
        // field still match the user's template instead of failing the whole regex.
        if !inside_optional && i + 1 < nodes.len() {
            if let (TemplateNode::Literal(sep), TemplateNode::Var(raw_name)) =
                (&nodes[i], &nodes[i + 1])
            {
                let canon = canonical_var_key(raw_name).unwrap_or("ignored");
                let followed_by_closing_bracket = matches!(
                    nodes.get(i + 2),
                    Some(TemplateNode::Literal(next_lit))
                        if next_lit.starts_with(']') || next_lit.starts_with(')')
                );
                if is_pure_separator_literal(sep)
                    && is_auto_optional_slot(canon)
                    && !followed_by_closing_bracket
                {
                    let sep_last = sep.chars().last();
                    out.push_str("(?:");
                    out.push_str(&regex::escape(sep));
                    emit_var_pattern(canon, sep_last, group_counts, out);
                    out.push_str(")?");
                    *last_char = None;
                    i += 2;
                    continue;
                }
            }
        }
        match &nodes[i] {
            TemplateNode::Literal(lit) => {
                if let Some(c) = lit.chars().last() {
                    *last_char = Some(c);
                }
                out.push_str(&regex::escape(lit));
            }
            TemplateNode::Var(raw_name) => {
                let canon = canonical_var_key(raw_name).unwrap_or("ignored");
                emit_var_pattern(canon, *last_char, group_counts, out);
                *last_char = None;
            }
            TemplateNode::Conditional { branches, has_else } => {
                let non_empty: Vec<&[TemplateNode]> = branches
                    .iter()
                    .filter(|b| !b.is_empty())
                    .map(Vec::as_slice)
                    .collect();
                if !non_empty.is_empty() {
                    let any_empty = non_empty.len() < branches.len();
                    let is_optional = !*has_else || any_empty;
                    let entry_last = *last_char;
                    out.push_str("(?:");
                    for (branch_idx, branch) in non_empty.iter().enumerate() {
                        if branch_idx > 0 {
                            out.push('|');
                        }
                        let mut branch_last = entry_last;
                        emit_nodes(branch, group_counts, out, &mut branch_last, true);
                    }
                    out.push(')');
                    if is_optional {
                        out.push('?');
                    } else {
                        *last_char = None;
                    }
                }
            }
        }
        i += 1;
    }
}
