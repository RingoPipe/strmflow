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
                sections.push((cur_name.clone(), cur_map.clone()));
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur_map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    sections
}
