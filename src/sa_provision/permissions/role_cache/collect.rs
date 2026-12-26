use crate::job_control::JobControl;
use crate::models::AccountDriveRole;
use tokio::task::JoinSet;

pub(super) async fn collect_probe_roles(
    join_set: &mut JoinSet<AccountDriveRole>,
    control: Option<&JobControl>,
) -> Option<Vec<AccountDriveRole>> {
    let mut roles = Vec::with_capacity(join_set.len());
    if let Some(ctrl) = control {
        loop {
            if ctrl.is_cancelled() {
                join_set.abort_all();
                return None;
            }
            tokio::select! {
                biased;
                _ = ctrl.cancelled() => {
                    join_set.abort_all();
                    return None;
                }
                res = join_set.join_next() => {
                    let Some(res) = res else {
                        break;
                    };
                    if let Ok(role) = res {
                        roles.push(role);
                    }
                }
            }
        }
    } else {
        while let Some(res) = join_set.join_next().await {
            if let Ok(role) = res {
                roles.push(role);
            }
        }
    }
    Some(roles)
}
