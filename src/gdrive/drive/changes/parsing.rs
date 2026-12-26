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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_check_incomplete_search_accepts_false_or_missing_and_rejects_true() {
        assert!(check_incomplete_search(&json!({}), "ctx", 1).is_ok());
        assert!(check_incomplete_search(&json!({ "incompleteSearch": false }), "ctx", 2).is_ok());
        let err = check_incomplete_search(&json!({ "incompleteSearch": true }), "全量拉树", 3)
            .expect_err("incompleteSearch=true must fail");
        let msg = err.to_string();
        assert!(msg.contains("全量拉树"));
        assert!(msg.contains("第 3 页"));
        assert!(msg.contains("incompleteSearch=true"));
    }

    #[test]
    fn test_should_include_change_for_drive_filters_shared_and_my_drive() {
        // Removed changes without file payload are always passed through.
        assert!(should_include_change_for_drive("drv-1", true, None));
        assert!(should_include_change_for_drive("root", false, None));

        // Shared Drive accepts matching or empty driveId, rejects mismatched driveId.
        assert!(should_include_change_for_drive(
            "drv-1",
            true,
            Some(&json!({ "driveId": "drv-1" }))
        ));
        assert!(should_include_change_for_drive(
            "drv-1",
            true,
            Some(&json!({ "driveId": "  " }))
        ));
        assert!(should_include_change_for_drive(
            "drv-1",
            true,
            Some(&json!({}))
        ));
        assert!(!should_include_change_for_drive(
            "drv-1",
            true,
            Some(&json!({ "driveId": "drv-other" }))
        ));

        // My Drive ("root" or is_team_drive=false) excludes any item with a driveId.
        assert!(should_include_change_for_drive(
            "root",
            false,
            Some(&json!({}))
        ));
        assert!(!should_include_change_for_drive(
            "root",
            false,
            Some(&json!({ "driveId": "drv-1" }))
        ));
        assert!(!should_include_change_for_drive(
            "root",
            true,
            Some(&json!({ "driveId": "drv-1" }))
        ));
    }
}
