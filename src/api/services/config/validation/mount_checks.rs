use crate::models::{CloudStatusRule, SyncTask};

pub(in crate::api::services::config) fn check_removed_mount_checks_bound_tasks(
    prev_rules: &[CloudStatusRule],
    next_rules: &[CloudStatusRule],
    tasks: &[SyncTask],
) -> Result<(), String> {
    let next_ids: std::collections::HashSet<&str> = next_rules
        .iter()
        .map(|r| r.id.trim())
        .filter(|id| !id.is_empty())
        .collect();

    let mut conflicts: Vec<String> = Vec::new();
    for rule in prev_rules {
        let rule_id = rule.id.trim();
        if rule_id.is_empty() || next_ids.contains(rule_id) {
            continue;
        }
        let bound_tasks: Vec<String> = tasks
            .iter()
            .filter(|t| t.mount_check_group_id.trim() == rule_id)
            .map(|t| {
                let name = t.name.trim();
                if name.is_empty() {
                    t.id.clone()
                } else {
                    name.to_string()
                }
            })
            .collect();
        if !bound_tasks.is_empty() {
            let rule_label = if rule.name.trim().is_empty() {
                rule_id
            } else {
                rule.name.trim()
            };
            conflicts.push(format!(
                "掉盘检测规则「{}」仍被以下同步任务绑定：{}",
                rule_label,
                bound_tasks.join("、")
            ));
        }
    }

    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "无法删除已绑定的掉盘检测规则，请先在同步任务中解除绑定后再删除：{}",
            conflicts.join("；")
        ))
    }
}
