use std::collections::HashMap;

pub(super) fn parse_rclone_conf_sections(raw: &str) -> Vec<(String, HashMap<String, String>)> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut cur_name = String::new();
    let mut cur_map: HashMap<String, String> = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !cur_name.is_empty() {
                sections.push((cur_name.clone(), std::mem::take(&mut cur_map)));
            } else {
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if !cur_name.is_empty() {
            if let Some((k, v)) = trimmed.split_once('=') {
                cur_map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rclone_conf_sections_handles_comments_equals_in_values_and_multiple_remotes() {
        let raw = r#"
# leading comment
; semicolon comment
orphan_key = ignored

[  gd-main  ]
type = drive
token = {"access_token":"abc==","refresh_token":"rt-1"}
team_drive = 0AB123

[gd-backup]
; comment inside section
client_id = cid-2
invalid_line_without_equals
"#;
        let sections = parse_rclone_conf_sections(raw);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].0, "gd-main");
        assert_eq!(sections[0].1.get("type").map(String::as_str), Some("drive"));
        assert_eq!(
            sections[0].1.get("token").map(String::as_str),
            Some(r#"{"access_token":"abc==","refresh_token":"rt-1"}"#)
        );
        assert_eq!(
            sections[0].1.get("team_drive").map(String::as_str),
            Some("0AB123")
        );
        assert!(!sections[0].1.contains_key("orphan_key"));

        assert_eq!(sections[1].0, "gd-backup");
        assert_eq!(
            sections[1].1.get("client_id").map(String::as_str),
            Some("cid-2")
        );
        assert_eq!(sections[1].1.len(), 1);
    }

    #[test]
    fn parse_rclone_conf_sections_returns_empty_for_blank_or_empty_header() {
        assert!(parse_rclone_conf_sections("  \n# only comments\n").is_empty());
        assert!(parse_rclone_conf_sections("[   ]\nkey = val\n").is_empty());
    }
}
