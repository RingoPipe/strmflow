use anyhow::{bail, Result};

pub(crate) fn check_incomplete_search(
    val: &serde_json::Value,
    ctx_label: &str,
    page_num: usize,
) -> Result<()> {
    if val
        .get("incompleteSearch")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        bail!(
            "{} 第 {} 页收到 Google Drive incompleteSearch=true（结果不完整），已中止以防止覆盖本地目录树",
            ctx_label,
            page_num
        );
    }
    Ok(())
}

pub(crate) fn should_include_change_for_drive(
    drive_id: &str,
    is_team_drive: bool,
    file_obj: Option<&serde_json::Value>,
) -> bool {
    let Some(f) = file_obj else {
        return true;
    };
    let file_drive_id = f
        .get("driveId")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim();
    if is_team_drive && drive_id != "root" {
        // Shared drive query already scopes by driveId; only reject explicit mismatch
        file_drive_id.is_empty() || file_drive_id == drive_id
    } else {
        // My Drive ("root") must exclude items belonging to any Shared Drive
        file_drive_id.is_empty()
    }
}
