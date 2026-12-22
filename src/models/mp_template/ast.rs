#[derive(Debug, Clone)]
pub(super) enum TemplateNode {
    Literal(String),
    Var(String),
    Conditional {
        branches: Vec<Vec<TemplateNode>>,
        has_else: bool,
    },
}

struct ConditionalFrame {
    branches: Vec<Vec<TemplateNode>>,
    current_branch: Vec<TemplateNode>,
    has_else: bool,
}

fn active_branch_mut<'a>(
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

fn strip_jinja_trim_markers(inner: &str) -> &str {
    let inner = inner.strip_prefix('-').unwrap_or(inner);
    let inner = inner.strip_suffix('-').unwrap_or(inner);
    inner.trim()
}

fn find_last_path_slash_outside_jinja(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut closing: Option<&[u8]> = None;
    let mut last_slash = None;
    while i < bytes.len() {
        if let Some(end_delim) = closing {
            if bytes[i..].starts_with(end_delim) {
                closing = None;
                i += end_delim.len();
                continue;
            }
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"{{") {
            closing = Some(b"}}");
            i += 2;
        } else if bytes[i..].starts_with(b"{%") {
            closing = Some(b"%}");
            i += 2;
        } else {
            if bytes[i] == b'/' {
                last_slash = Some(i);
            }
            i += 1;
        }
    }
    last_slash
}

fn strip_trailing_file_ext_var(input: &str) -> &str {
    let trimmed = input.trim_end();
    if let Some(before_close) = trimmed.strip_suffix("}}") {
        if let Some(open_pos) = before_close.rfind("{{") {
            let expr = strip_jinja_trim_markers(&before_close[open_pos + 2..]);
            let norm: String = expr
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if norm == "fileext" {
                return before_close[..open_pos].trim();
            }
        }
    }
    trimmed
}

/// Extracts the filename stem portion (after the last `/` outside Jinja2 delimiters,
/// excluding trailing `{{fileExt}}`) from a MoviePilot/NEO Jinja2 rename template.
pub(super) fn extract_filename_template(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return String::new();
    }
    let last_seg = match find_last_path_slash_outside_jinja(&normalized) {
        Some(pos) => normalized[pos + 1..].trim(),
        None => normalized.as_str(),
    };
    strip_trailing_file_ext_var(last_seg).trim().to_string()
}

pub(super) fn parse_template_nodes(input: &str) -> Vec<TemplateNode> {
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

pub(super) fn canonical_var_key(raw: &str) -> Option<&'static str> {
    let norm: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "title" | "entitle" | "originaltitle" | "originalname" | "name" => Some("title"),
        "year" => Some("year"),
        "seasonepisode" => Some("season_episode"),
        "season" | "seasonfmt" | "seasonyear" => Some("season"),
        "episode" | "episodefmt" => Some("episode"),
        "episodetitle" => Some("episode_title"),
        "videoformat" | "pix" | "resourcepix" | "resolution" => Some("video_format"),
        "resourcetype" | "edition" | "source" | "websource" => Some("resource_type"),
        "videocodec" | "videoencode" => Some("video_codec"),
        "audiocodec" | "audioencode" => Some("audio_codec"),
        "effect" | "resourceeffect" | "hdr" | "bitdepth" => Some("effect"),
        "releasegroup" | "resourceteam" | "group" | "team" => Some("release_group"),
        "language" | "lang" | "subtitle" => Some("language"),
        "customization" | "custom" => Some("customization"),
        "part" | "tmdbid" | "imdbid" | "fileext" | "framerate" | "fps" | "version"
        | "mediatype" => Some("ignored"),
        _ => None,
    }
}

pub(super) fn template_mentions_var(template: &str, expected: &str) -> bool {
    let filename_tpl = extract_filename_template(template);
    if filename_tpl.is_empty() {
        return false;
    }
    fn walk(nodes: &[TemplateNode], expected: &str) -> bool {
        nodes.iter().any(|n| match n {
            TemplateNode::Var(raw) => canonical_var_key(raw) == Some(expected),
            TemplateNode::Conditional { branches, .. } => {
                branches.iter().any(|b| walk(b, expected))
            }
            TemplateNode::Literal(_) => false,
        })
    }
    walk(&parse_template_nodes(&filename_tpl), expected)
}
