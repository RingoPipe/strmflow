use super::whitespace::collapse_excess_blank_lines;
use regex::Regex;
use std::sync::OnceLock;

fn downgrade_table_html(table_inner: &str, re_tr: &Regex, re_th: &Regex, re_td: &Regex) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut has_headers = false;
    for (idx, tr_cap) in re_tr.captures_iter(table_inner).enumerate() {
        let row_inner = tr_cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let ths: Vec<&str> = re_th
            .captures_iter(row_inner)
            .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
            .collect();
        let tds: Vec<&str> = re_td
            .captures_iter(row_inner)
            .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
            .collect();
        if !ths.is_empty() && tds.is_empty() && idx == 0 {
            has_headers = true;
            continue;
        }
        let mut cells: Vec<&str> = Vec::with_capacity(ths.len() + tds.len());
        cells.extend(ths);
        cells.extend(tds);
        if cells.is_empty() {
            continue;
        }
        match (cells.len(), has_headers) {
            (2, false) => lines.push(format!("{}：{}", cells[0], cells[1])),
            (4, false) => lines.push(format!(
                "{}：{} · {}：{}",
                cells[0], cells[1], cells[2], cells[3]
            )),
            _ => lines.push(cells.join(" · ")),
        }
    }
    format!("{}\n", lines.join("\n"))
}

fn filter_legacy_html_tags(text: &str, re_all_tag: &Regex) -> String {
    let mut span_is_spoiler_stack: Vec<bool> = Vec::new();
    re_all_tag
        .replace_all(text, |caps: &regex::Captures| {
            let raw_tag = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let is_close = caps.get(1).map(|m| m.as_str() == "/").unwrap_or(false);
            let name = caps
                .get(2)
                .map(|m| m.as_str().to_ascii_lowercase())
                .unwrap_or_default();
            if name == "span" {
                if !is_close {
                    let is_spoiler = raw_tag.contains("tg-spoiler");
                    span_is_spoiler_stack.push(is_spoiler);
                    if is_spoiler {
                        return raw_tag.to_string();
                    }
                    return String::new();
                }
                if span_is_spoiler_stack.pop() == Some(true) {
                    return raw_tag.to_string();
                }
                return String::new();
            }
            if matches!(
                name.as_str(),
                "b" | "strong"
                    | "i"
                    | "em"
                    | "u"
                    | "ins"
                    | "s"
                    | "strike"
                    | "del"
                    | "a"
                    | "code"
                    | "pre"
                    | "blockquote"
                    | "tg-spoiler"
                    | "tg-time"
                    | "tg-emoji"
            ) {
                raw_tag.to_string()
            } else {
                String::new()
            }
        })
        .into_owned()
}

/// Converts Rich HTML gracefully into classic Telegram `parse_mode="HTML"` for automatic fallback
/// when `sendRichMessage` is unavailable or rejected by an older gateway.
pub(crate) fn downgrade_rich_html_to_legacy_html(rich_html: &str) -> String {
    static RE_COMMENT: OnceLock<Regex> = OnceLock::new();
    static RE_IMG: OnceLock<Regex> = OnceLock::new();
    static RE_BTN_ROW: OnceLock<Regex> = OnceLock::new();
    static RE_BTN: OnceLock<Regex> = OnceLock::new();
    static RE_TABLE: OnceLock<Regex> = OnceLock::new();
    static RE_TR: OnceLock<Regex> = OnceLock::new();
    static RE_TH: OnceLock<Regex> = OnceLock::new();
    static RE_TD: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_SUM: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_PLAIN: OnceLock<Regex> = OnceLock::new();
    static RE_HEADING: OnceLock<Regex> = OnceLock::new();
    static RE_FOOTER: OnceLock<Regex> = OnceLock::new();
    static RE_P: OnceLock<Regex> = OnceLock::new();
    static RE_BR: OnceLock<Regex> = OnceLock::new();
    static RE_HR: OnceLock<Regex> = OnceLock::new();
    static RE_MARK: OnceLock<Regex> = OnceLock::new();
    static RE_LI: OnceLock<Regex> = OnceLock::new();
    static RE_ALL_TAG: OnceLock<Regex> = OnceLock::new();

    if rich_html.trim().is_empty() {
        return String::new();
    }
    let re_comment = RE_COMMENT.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap());
    let re_img = RE_IMG.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    let re_btn_row = RE_BTN_ROW
        .get_or_init(|| Regex::new(r"(?is)<tg-button-row\b[^>]*>.*?</tg-button-row>").unwrap());
    let re_btn =
        RE_BTN.get_or_init(|| Regex::new(r"(?is)<tg-button\b[^>]*>(.*?)</tg-button>").unwrap());
    let re_table =
        RE_TABLE.get_or_init(|| Regex::new(r"(?is)<table\b[^>]*>(.*?)</table>").unwrap());
    let re_tr = RE_TR.get_or_init(|| Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap());
    let re_th = RE_TH.get_or_init(|| Regex::new(r"(?is)<th\b[^>]*>(.*?)</th>").unwrap());
    let re_td = RE_TD.get_or_init(|| Regex::new(r"(?is)<td\b[^>]*>(.*?)</td>").unwrap());
    let re_details_sum = RE_DETAILS_SUM.get_or_init(|| {
        Regex::new(r"(?is)<details\b[^>]*>\s*<summary\b[^>]*>(.*?)</summary>(.*?)</details>")
            .unwrap()
    });
    let re_details_plain = RE_DETAILS_PLAIN
        .get_or_init(|| Regex::new(r"(?is)<details\b[^>]*>(.*?)</details>").unwrap());
    let re_heading =
        RE_HEADING.get_or_init(|| Regex::new(r"(?is)<h[1-6]\b[^>]*>(.*?)</h[1-6]>").unwrap());
    let re_footer =
        RE_FOOTER.get_or_init(|| Regex::new(r"(?is)<footer\b[^>]*>(.*?)</footer>").unwrap());
    let re_p = RE_P.get_or_init(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").unwrap());
    let re_br = RE_BR.get_or_init(|| Regex::new(r"(?is)<br\s*/?>").unwrap());
    let re_hr = RE_HR.get_or_init(|| Regex::new(r"(?is)<hr\s*/?>").unwrap());
    let re_mark = RE_MARK.get_or_init(|| Regex::new(r"(?is)<mark\b[^>]*>(.*?)</mark>").unwrap());
    let re_li = RE_LI.get_or_init(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
    let re_all_tag =
        RE_ALL_TAG.get_or_init(|| Regex::new(r"(?is)<(/?)([a-zA-Z0-9-]+)[^>]*>").unwrap());

    let mut text = re_comment.replace_all(rich_html, "").into_owned();
    text = re_img.replace_all(&text, "").into_owned();
    text = re_btn_row.replace_all(&text, "").into_owned();
    text = re_btn.replace_all(&text, "<b>$1</b>").into_owned();

    text = re_table
        .replace_all(&text, |caps: &regex::Captures| {
            let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            downgrade_table_html(inner, re_tr, re_th, re_td)
        })
        .into_owned();

    text = re_details_sum
        .replace_all(&text, |caps: &regex::Captures| {
            let sum = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let body = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            format!("<b>{}</b>\n{}\n", sum, body)
        })
        .into_owned();
    text = re_details_plain.replace_all(&text, "$1\n").into_owned();
    text = re_heading.replace_all(&text, "<b>$1</b>\n").into_owned();
    text = re_footer.replace_all(&text, "<i>$1</i>\n").into_owned();
    text = re_mark.replace_all(&text, "<b>$1</b>").into_owned();
    text = re_li.replace_all(&text, "• $1\n").into_owned();
    text = re_p.replace_all(&text, "$1\n").into_owned();
    text = re_br.replace_all(&text, "\n").into_owned();
    text = re_hr.replace_all(&text, "\n").into_owned();

    text = filter_legacy_html_tags(&text, re_all_tag);
    collapse_excess_blank_lines(&text)
}
