use super::super::GdrivePoolClient;
use crate::gdrive::AccountHealthSnapshot;
use crate::models::GoogleAccount;

impl GdrivePoolClient<'_> {
    pub fn get_account_health_snapshots(
        &self,
        accounts: &[GoogleAccount],
    ) -> Vec<AccountHealthSnapshot> {
        let pool = self.inner.pool.lock();
        let now = self.inner.now();
        accounts
            .iter()
            .map(|acc| {
                let st = pool.health.get(&acc.id);
                let cooldown_remaining_secs = st
                    .and_then(|s| s.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .filter(|d| !d.is_zero())
                    .map(|d| d.as_secs().max(1))
                    .unwrap_or(0);
                let dead_reason = st.and_then(|s| s.dead_reason.clone());
                let mut denied: Vec<String> = st
                    .map(|s| {
                        s.read_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                denied.sort();
                let mut write_denied: Vec<String> = st
                    .map(|s| {
                        s.write_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                write_denied.sort();
                let status = if !acc.enabled {
                    "disabled".to_string()
                } else if dead_reason.is_some() {
                    "dead".to_string()
                } else if cooldown_remaining_secs > 0 {
                    "cooling".to_string()
                } else if !denied.is_empty() {
                    "restricted".to_string()
                } else {
                    "healthy".to_string()
                };
                AccountHealthSnapshot {
                    account_id: acc.id.clone(),
                    status,
                    inflight: st.map(|s| s.inflight).unwrap_or(0),
                    total_requests: st.map(|s| s.total_requests).unwrap_or(0),
                    total_errors: st.map(|s| s.total_errors).unwrap_or(0),
                    avg_latency_ms: st.map(|s| s.avg_latency_ms.round() as u64).unwrap_or(0),
                    consecutive_failures: st.map(|s| s.consecutive_failures).unwrap_or(0),
                    cooldown_remaining_secs,
                    dead_reason,
                    denied_drives: denied,
                    write_denied_drives: write_denied,
                }
            })
            .collect()
    }
}
