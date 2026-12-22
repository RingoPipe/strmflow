pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = cleaned.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_semver(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(cand), Some(cur)) => cand > cur,
        _ => false,
    }
}

pub fn split_image_repo_and_tag(image_ref: &str) -> (String, String) {
    let without_digest = image_ref.trim().split('@').next().unwrap_or("").trim();
    let last_slash = without_digest.rfind('/');
    let last_colon = without_digest.rfind(':');
    match (last_slash, last_colon) {
        (Some(s), Some(c)) if c > s => (
            without_digest[..c].to_string(),
            without_digest[c + 1..].to_string(),
        ),
        (None, Some(c)) => (
            without_digest[..c].to_string(),
            without_digest[c + 1..].to_string(),
        ),
        _ => (without_digest.to_string(), "latest".to_string()),
    }
}

pub fn infer_channel_from_image_tag(image_ref: &str) -> Option<String> {
    let trimmed = image_ref.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (_, tag) = split_image_repo_and_tag(trimmed);
    let lower = tag.to_ascii_lowercase();
    if lower == "dev" || lower.starts_with("dev-") {
        Some("dev".to_string())
    } else {
        Some("stable".to_string())
    }
}

pub fn resolve_effective_channel(configured: &str, runtime_channel: &str) -> String {
    match configured.trim().to_ascii_lowercase().as_str() {
        "stable" => "stable".to_string(),
        "dev" => "dev".to_string(),
        _ => {
            if runtime_channel == "dev" {
                "dev".to_string()
            } else {
                "stable".to_string()
            }
        }
    }
}

pub fn build_target_image_for_channel(current_image: &str, channel: &str) -> String {
    let (repo, _) = split_image_repo_and_tag(current_image);
    let target_tag = if channel == "dev" { "dev" } else { "latest" };
    if repo.is_empty() {
        format!("ghcr.io/ringopipe/strmflow:{}", target_tag)
    } else {
        format!("{}:{}", repo, target_tag)
    }
}

pub fn is_pinned_version_tag(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "latest" || lower == "dev" {
        return false;
    }
    lower.starts_with("dev-")
        || parse_semver(&lower).is_some()
        || lower.chars().all(|c| c.is_ascii_digit() || c == '.')
}

pub fn compose_drift_warning_for_channel(
    current_image: &str,
    effective_channel: &str,
) -> Option<String> {
    let runtime_channel = infer_channel_from_image_tag(current_image)?;
    if runtime_channel != effective_channel {
        let (_, cur_tag) = split_image_repo_and_tag(current_image);
        let target_tag = if effective_channel == "dev" {
            "dev"
        } else {
            "latest"
        };
        return Some(format!(
            "当前容器以 :{}（{} 通道）启动，跨通道更新为 :{} 后，请同步修改宿主机 compose.yaml 中的镜像标签，否则下次执行 docker compose up -d 或在 Dockge 重建时会回退到 :{}",
            cur_tag, runtime_channel, target_tag, cur_tag
        ));
    }
    None
}

pub fn pinned_tag_warning_for_image(
    current_image: &str,
    effective_channel: &str,
) -> Option<String> {
    let (_, cur_tag) = split_image_repo_and_tag(current_image);
    if is_pinned_version_tag(&cur_tag) {
        let floating = if effective_channel == "dev" {
            "dev"
        } else {
            "latest"
        };
        return Some(format!(
            "当前容器镜像使用固定标签 :{}，建议将宿主机 compose.yaml 改为浮动标签 :{}，以确保面板更新与 Compose/Dockge 重建完全一致",
            cur_tag, floating
        ));
    }
    None
}
