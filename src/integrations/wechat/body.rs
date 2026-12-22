use serde_json::{json, Value};

const WECHAT_APP_SAFE_BYTES: usize = 1950;
const WECHAT_BOT_TEXT_SAFE_BYTES: usize = 1950;
const WECHAT_BOT_MD_SAFE_BYTES: usize = 3900;

#[derive(Debug, Clone)]
pub(in crate::integrations) enum WeChatPayload {
    Text(String),
    Markdown(String),
    News {
        title: String,
        description: String,
        url: String,
        picurl: String,
    },
}

pub(super) fn split_utf8_by_bytes(raw: &str, max_bytes: usize) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.len() <= max_bytes {
        return vec![trimmed.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in trimmed.lines() {
        let add_len = if cur.is_empty() {
            line.len()
        } else {
            1 + line.len()
        };
        if !cur.is_empty() && cur.len() + add_len > max_bytes {
            chunks.push(cur);
            cur = String::new();
        }
        if line.len() > max_bytes {
            let mut rem = line;
            while !rem.is_empty() {
                if !cur.is_empty() {
                    chunks.push(cur);
                    cur = String::new();
                }
                let mut end = rem.len().min(max_bytes);
                while end > 0 && !rem.is_char_boundary(end) {
                    end -= 1;
                }
                if end == 0 {
                    end = rem
                        .chars()
                        .next()
                        .map(|c| c.len_utf8())
                        .unwrap_or(rem.len());
                }
                chunks.push(rem[..end].to_string());
                rem = &rem[end..];
            }
        } else {
            if !cur.is_empty() {
                cur.push('\n');
            }
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

fn truncate_utf8_bytes_with_ellipsis(text: &str, max_bytes: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    if max_bytes <= 3 {
        return ".".repeat(max_bytes);
    }
    let budget = max_bytes - 3;
    let mut end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > budget {
            break;
        }
        end = next;
    }
    format!("{}...", &trimmed[..end])
}

pub(super) fn build_wechat_body_chunks(
    payload: &WeChatPayload,
    is_bot: bool,
    touser: &str,
    agent_id: i64,
) -> Vec<Value> {
    match payload {
        WeChatPayload::Text(text) => {
            let limit = if is_bot {
                WECHAT_BOT_TEXT_SAFE_BYTES
            } else {
                WECHAT_APP_SAFE_BYTES
            };
            split_utf8_by_bytes(text, limit)
                .into_iter()
                .map(|chunk| {
                    if is_bot {
                        json!({ "msgtype": "text", "text": { "content": chunk } })
                    } else {
                        json!({
                            "touser": touser,
                            "msgtype": "text",
                            "agentid": agent_id,
                            "text": { "content": chunk }
                        })
                    }
                })
                .collect()
        }
        WeChatPayload::Markdown(md) => {
            let limit = if is_bot {
                WECHAT_BOT_MD_SAFE_BYTES
            } else {
                WECHAT_APP_SAFE_BYTES
            };
            split_utf8_by_bytes(md, limit)
                .into_iter()
                .map(|chunk| {
                    if is_bot {
                        json!({ "msgtype": "markdown", "markdown": { "content": chunk } })
                    } else {
                        json!({
                            "touser": touser,
                            "msgtype": "markdown",
                            "agentid": agent_id,
                            "markdown": { "content": chunk }
                        })
                    }
                })
                .collect()
        }
        WeChatPayload::News {
            title,
            description,
            url,
            picurl,
        } => {
            let mut article = json!({
                "title": truncate_utf8_bytes_with_ellipsis(title, 128),
                "description": truncate_utf8_bytes_with_ellipsis(description, 512),
                "url": if url.trim().is_empty() { "https://github.com/RingoPipe/strmflow" } else { url.trim() },
            });
            if !picurl.trim().is_empty() {
                article["picurl"] = json!(picurl.trim());
            }
            if is_bot {
                vec![json!({ "msgtype": "news", "news": { "articles": [article] } })]
            } else {
                vec![json!({
                    "touser": touser,
                    "msgtype": "news",
                    "agentid": agent_id,
                    "news": { "articles": [article] }
                })]
            }
        }
    }
}
