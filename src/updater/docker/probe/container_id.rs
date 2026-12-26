pub(super) fn extract_container_id_from_text(text: &str) -> Option<String> {
    for line in text.lines() {
        for marker in ["/docker/containers/", "/docker-", "/docker/"] {
            if let Some(idx) = line.find(marker) {
                let rest = &line[idx + marker.len()..];
                let cand: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
                if cand.len() >= 12 {
                    return Some(cand);
                }
            }
        }
    }
    None
}

pub(super) fn candidate_self_container_ids() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |id: &str| {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    if let Ok(mountinfo) = std::fs::read_to_string("/proc/self/mountinfo") {
        if let Some(id) = extract_container_id_from_text(&mountinfo) {
            push_unique(&id);
        }
    }
    if let Ok(cgroup) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(id) = extract_container_id_from_text(&cgroup) {
            push_unique(&id);
        }
    }
    if let Ok(hostname) = std::env::var("HOSTNAME") {
        push_unique(&hostname);
    }
    if let Ok(etc_hostname) = std::fs::read_to_string("/etc/hostname") {
        push_unique(&etc_hostname);
    }
    out
}
