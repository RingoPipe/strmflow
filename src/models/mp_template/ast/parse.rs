use super::nodes::{strip_jinja_trim_markers, TemplateNode};

struct ConditionalFrame {
    branches: Vec<Vec<TemplateNode>>,
    current_branch: Vec<TemplateNode>,
    has_else: bool,
}

const fn active_branch_mut<'a>(
    root: &'a mut Vec<TemplateNode>,
    cond_stack: &'a mut [ConditionalFrame],
) -> &'a mut Vec<TemplateNode> {
    if let Some(frame) = cond_stack.last_mut() {
        &mut frame.current_branch
    } else {
        root
    }
}

fn push_conditional_node(
    target: &mut Vec<TemplateNode>,
    mut branches: Vec<Vec<TemplateNode>>,
    current_branch: Vec<TemplateNode>,
    has_else: bool,
) {
    branches.push(current_branch);
    if branches.iter().any(|b| !b.is_empty()) {
        target.push(TemplateNode::Conditional { branches, has_else });
    }
}

fn starts_with_keyword_ignore_ascii_case(tag: &str, keyword: &str) -> bool {
    let bytes = tag.as_bytes();
    let kw = keyword.as_bytes();
    if bytes.len() <= kw.len() || !bytes[..kw.len()].eq_ignore_ascii_case(kw) {
        return false;
    }
    let next = bytes[kw.len()];
    next.is_ascii_whitespace() || next == b'('
}

pub(in super::super) fn parse_template_nodes(input: &str) -> Vec<TemplateNode> {
    let mut root: Vec<TemplateNode> = Vec::new();
    let mut cond_stack: Vec<ConditionalFrame> = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let next_pos = [rest.find("{{"), rest.find("{%"), rest.find("{#")]
            .into_iter()
            .flatten()
            .min();
        let Some(pos) = next_pos else {
            active_branch_mut(&mut root, &mut cond_stack)
                .push(TemplateNode::Literal(rest.to_string()));
            break;
        };
        if pos > 0 {
            active_branch_mut(&mut root, &mut cond_stack)
                .push(TemplateNode::Literal(rest[..pos].to_string()));
            rest = &rest[pos..];
        }
        if rest.starts_with("{{") {
            let Some(end) = rest.find("}}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            let expr = strip_jinja_trim_markers(&rest[2..end]);
            let var_name = expr
                .split('|')
                .next()
                .unwrap_or(expr)
                .split('.')
                .next()
                .unwrap_or(expr)
                .trim();
            if !var_name.is_empty() {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Var(var_name.to_string()));
            }
            rest = &rest[end + 2..];
        } else if rest.starts_with("{%") {
            let Some(rel_end) = rest[2..].find("%}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            let tag = strip_jinja_trim_markers(&rest[2..rel_end + 2]);
            if starts_with_keyword_ignore_ascii_case(tag, "if") {
                cond_stack.push(ConditionalFrame {
                    branches: Vec::new(),
                    current_branch: Vec::new(),
                    has_else: false,
                });
            } else if starts_with_keyword_ignore_ascii_case(tag, "elif") {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                }
            } else if tag.eq_ignore_ascii_case("else") {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                    frame.has_else = true;
                }
            } else if tag.eq_ignore_ascii_case("endif") {
                if let Some(frame) = cond_stack.pop() {
                    let parent = active_branch_mut(&mut root, &mut cond_stack);
                    push_conditional_node(
                        parent,
                        frame.branches,
                        frame.current_branch,
                        frame.has_else,
                    );
                }
            }
            rest = &rest[rel_end + 4..];
        } else if rest.starts_with("{#") {
            let Some(rel_end) = rest[2..].find("#}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            rest = &rest[rel_end + 4..];
        }
    }
    while let Some(frame) = cond_stack.pop() {
        let parent = active_branch_mut(&mut root, &mut cond_stack);
        push_conditional_node(parent, frame.branches, frame.current_branch, false);
    }
    root
}
