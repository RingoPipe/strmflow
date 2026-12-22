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
