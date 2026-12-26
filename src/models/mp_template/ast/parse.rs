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

pub(in super::super) fn parse_template_nodes(input: &str) -> Vec<TemplateNode> {
    let mut root: Vec<TemplateNode> = Vec::new();
    let mut cond_stack: Vec<ConditionalFrame> = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let next_var = rest.find("{{");
        let next_tag = rest.find("{%");
        let next_pos = match (next_var, next_tag) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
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
            let Some(end) = rest.find("%}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            let tag = strip_jinja_trim_markers(&rest[2..end]);
            let low = tag.to_ascii_lowercase();
            if low.starts_with("if ") || low.starts_with("if(") {
                cond_stack.push(ConditionalFrame {
                    branches: Vec::new(),
                    current_branch: Vec::new(),
                    has_else: false,
                });
            } else if low.starts_with("elif ") || low.starts_with("elif(") {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                }
            } else if low == "else" {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                    frame.has_else = true;
                }
            } else if low.starts_with("endif") {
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
            rest = &rest[end + 2..];
        }
    }
    while let Some(frame) = cond_stack.pop() {
        let parent = active_branch_mut(&mut root, &mut cond_stack);
        push_conditional_node(parent, frame.branches, frame.current_branch, false);
    }
    root
}
