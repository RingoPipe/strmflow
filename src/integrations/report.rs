use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub logs: Vec<String>,
    pub succeeded: usize,
    pub failed: Vec<String>,
}

impl DispatchReport {
    pub fn record_success(&mut self, msg: String) {
        self.succeeded += 1;
        self.logs.push(msg);
    }

    pub fn record_failure(&mut self, msg: String) {
        self.failed.push(msg.clone());
        self.logs.push(msg);
    }

    pub fn merge(&mut self, other: Self) {
        self.succeeded += other.succeeded;
        self.logs.extend(other.logs);
        self.failed.extend(other.failed);
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.logs.is_empty()
    }

    pub fn into_logs(self) -> Vec<String> {
        self.logs
    }

    pub fn into_classified_logs(self) -> Vec<(bool, String)> {
        let mut failed_counts: HashMap<String, usize> = HashMap::new();
        for msg in self.failed {
            *failed_counts.entry(msg).or_insert(0) += 1;
        }
        self.logs
            .into_iter()
            .map(|msg| {
                let is_failure = if let Some(count) = failed_counts.get_mut(&msg) {
                    if *count > 0 {
                        *count -= 1;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                (is_failure, msg)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::DispatchReport;

    #[test]
    fn default_report_is_empty_without_failures() {
        let report = DispatchReport::default();
        assert!(report.is_empty());
        assert!(!report.has_failures());
        assert_eq!(report.succeeded, 0);
        assert!(report.into_logs().is_empty());
    }

    #[test]
    fn record_and_merge_preserve_counts_and_order() {
        let mut a = DispatchReport::default();
        a.record_success("ok-1".to_string());
        a.record_failure("err-1".to_string());

        let mut b = DispatchReport::default();
        b.record_success("ok-2".to_string());
        b.record_failure("err-2".to_string());

        a.merge(b);
        assert!(!a.is_empty());
        assert!(a.has_failures());
        assert_eq!(a.succeeded, 2);
        assert_eq!(a.failed, vec!["err-1", "err-2"]);
        assert_eq!(a.into_logs(), vec!["ok-1", "err-1", "ok-2", "err-2"]);
    }

    #[test]
    fn into_classified_logs_tracks_duplicate_messages_by_failure_count() {
        let mut report = DispatchReport::default();
        report.record_failure("dup".to_string());
        report.record_success("dup".to_string());
        report.record_failure("only-fail".to_string());
        report.record_success("only-ok".to_string());

        let classified = report.into_classified_logs();
        assert_eq!(
            classified,
            vec![
                (true, "dup".to_string()),
                (false, "dup".to_string()),
                (true, "only-fail".to_string()),
                (false, "only-ok".to_string()),
            ]
        );
    }

    #[test]
    fn merge_empty_and_multiple_duplicate_failures_classify_accurately() {
        assert!(DispatchReport::default().into_classified_logs().is_empty());

        let mut report = DispatchReport::default();
        report.record_failure("dup-err".to_string());
        report.record_failure("dup-err".to_string());
        report.record_success("dup-err".to_string());
        report.merge(DispatchReport::default());

        assert_eq!(report.succeeded, 1);
        assert_eq!(
            report.failed,
            vec!["dup-err".to_string(), "dup-err".to_string()]
        );
        assert_eq!(
            report.into_classified_logs(),
            vec![
                (true, "dup-err".to_string()),
                (true, "dup-err".to_string()),
                (false, "dup-err".to_string()),
            ]
        );
    }
}
