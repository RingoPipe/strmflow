use crate::engine::SyncCoordinator;

impl SyncCoordinator {
    pub fn should_emit_log_for_level(effective_level: &str, event_level_upper: &str) -> bool {
        let lvl = effective_level.trim().to_ascii_lowercase();
        let rank_from_token = |token: &str| -> Option<u8> {
            match token.trim().to_ascii_lowercase().as_str() {
                "off" => Some(0),
                "error" => Some(1),
                "quiet" | "warn" | "warning" => Some(2),
                "info" => Some(3),
                "debug" => Some(4),
                "trace" => Some(5),
                _ => None,
            }
        };
        let threshold: u8 = if let Some(r) = rank_from_token(&lvl) {
            r
        } else if lvl.contains('=') {
            const LOG_TARGET: &str = "strmflow::engine::logging";
            let mut best_target_match: Option<(usize, u8)> = None;
            let mut bare_default: Option<u8> = None;
            for seg in lvl.split(',') {
                let s = seg.trim();
                if s.is_empty() {
                    continue;
                }
                if let Some((target_raw, val)) = s.split_once('=') {
                    let target = target_raw.trim();
                    let Some(rank) = rank_from_token(val) else {
                        continue;
                    };
                    let matches_target = LOG_TARGET == target
                        || LOG_TARGET
                            .strip_prefix(target)
                            .is_some_and(|rest| rest.starts_with("::"));
                    if matches_target
                        && best_target_match
                            .map(|(best_len, _)| target.len() >= best_len)
                            .unwrap_or(true)
                    {
                        best_target_match = Some((target.len(), rank));
                    }
                } else if let Some(rank) = rank_from_token(s) {
                    bare_default = Some(rank);
                }
            }
            best_target_match
                .map(|(_, r)| r)
                .or(bare_default)
                .unwrap_or(3)
        } else {
            3
        };
        let event_rank: u8 = match event_level_upper {
            "ERROR" => 1,
            "WARN" | "WARNING" => 2,
            "INFO" | "SUCCESS" => 3,
            "DEBUG" => 4,
            "TRACE" => 5,
            _ => 3,
        };
        threshold >= event_rank
    }
}
