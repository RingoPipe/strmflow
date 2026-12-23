/// Splits MarkdownV2 text safely along line boundaries without severing escape pairs.
pub(crate) fn split_telegram_markdown_v2_chunks(
    md: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let trimmed = md.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in trimmed.lines() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        let line_chars = line.chars().count();
        let cur_chars = current.chars().count();
        if !current.is_empty() && cur_chars + 1 + line_chars > limit {
            chunks.push(current);
            current = line.to_string();
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}
