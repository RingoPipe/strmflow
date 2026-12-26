use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const KNOWN_WORKFLOW_TRIGGER_KINDS: &[&str] = &[
    "trigger_manual",
    "trigger_cron",
    "trigger_webhook",
    "trigger_event",
];

pub const KNOWN_WORKFLOW_NODE_KINDS: &[&str] = &[
    "trigger_manual",
    "trigger_cron",
    "trigger_webhook",
    "trigger_event",
    "condition",
    "delay",
    "merge",
    "drive_pull_tree",
    "drive_incremental",
    "drive_dedupe",
    "task_sync",
    "media_migrate",
    "rclone_refresh",
    "emby_refresh",
    "notify_message",
    "http_request",
];

pub const VALID_WORKFLOW_SOURCE_PORTS: &[&str] = &["out", "true", "false"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowErrorPolicy {
    #[default]
    Stop,
    Continue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    /// Trigger: "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event"
    /// Control: "condition" | "delay" | "merge"
    /// Core:    "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync" | "media_migrate"
    /// Ext:     "rclone_refresh" | "emby_refresh" | "notify_message" | "http_request"
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub on_error: WorkflowErrorPolicy,
}

impl WorkflowNode {
    pub fn is_known_kind(&self) -> bool {
        KNOWN_WORKFLOW_NODE_KINDS.contains(&self.kind.as_str())
    }

    pub fn is_trigger(&self) -> bool {
        KNOWN_WORKFLOW_TRIGGER_KINDS.contains(&self.kind.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowEdge {
    #[serde(default)]
    pub id: String,
    pub source: String,
    /// "out" | "true" | "false"
    #[serde(default = "default_workflow_port")]
    pub source_port: String,
    pub target: String,
}

impl WorkflowEdge {
    pub fn effective_source_port(&self) -> &str {
        let trimmed = self.source_port.trim();
        if trimmed.is_empty() {
            "out"
        } else {
            trimmed
        }
    }

    pub fn is_valid_source_port(&self) -> bool {
        VALID_WORKFLOW_SOURCE_PORTS.contains(&self.effective_source_port())
    }
}

fn default_workflow_port() -> String {
    "out".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub webhook_token: String,
    #[serde(default)]
    pub nodes: Vec<WorkflowNode>,
    #[serde(default)]
    pub edges: Vec<WorkflowEdge>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub last_run_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_status: String,
}

impl WorkflowDefinition {
    /// Validates structural model invariants without depending on runtime subsystems.
    pub fn validate_model(&self) -> Result<(), String> {
        let mut node_ids: HashSet<&str> = HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let id = node.id.trim();
            if id.is_empty() {
                return Err("workflow node id must not be empty".to_string());
            }
            if !node_ids.insert(node.id.as_str()) {
                return Err(format!("duplicate workflow node id '{}'", node.id));
            }
            if !node.x.is_finite() || !node.y.is_finite() {
                return Err(format!(
                    "workflow node '{}' has non-finite canvas coordinates",
                    node.id
                ));
            }
        }
        for edge in &self.edges {
            if edge.source == edge.target {
                return Err(format!(
                    "workflow edge cannot connect node '{}' to itself",
                    edge.source
                ));
            }
            if !node_ids.contains(edge.source.as_str()) || !node_ids.contains(edge.target.as_str())
            {
                return Err(format!(
                    "workflow edge references unknown node ({} -> {})",
                    edge.source, edge.target
                ));
            }
            if !edge.is_valid_source_port() {
                return Err(format!(
                    "workflow edge ({} -> {}) has invalid source_port '{}'",
                    edge.source, edge.target, edge.source_port
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNodeRun {
    pub node_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kind: String,
    /// "success" | "failed" | "skipped" | "cancelled"
    pub status: String,
    #[serde(default)]
    pub duration_ms: u128,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub branch_taken: Option<String>,
    #[serde(default)]
    pub strm_created: usize,
    #[serde(default)]
    pub strm_deleted: usize,
    #[serde(default)]
    pub changed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRunRecord {
    pub id: String,
    pub workflow_id: String,
    #[serde(default)]
    pub workflow_name: String,
    #[serde(default)]
    pub trigger_source: String,
    /// "running" | "success" | "failed" | "partial" | "cancelled" | "interrupted"
    pub status: String,
    #[serde(default = "Utc::now")]
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub duration_ms: u128,
    #[serde(default)]
    pub node_runs: Vec<WorkflowNodeRun>,
    #[serde(default)]
    pub summary: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_node(id: &str, kind: &str) -> WorkflowNode {
        WorkflowNode {
            id: id.to_string(),
            kind: kind.to_string(),
            label: id.to_string(),
            x: 10.0,
            y: 20.0,
            config: serde_json::json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }
    }

    fn sample_edge(source: &str, source_port: &str, target: &str) -> WorkflowEdge {
        WorkflowEdge {
            id: format!("{source}->{target}"),
            source: source.to_string(),
            source_port: source_port.to_string(),
            target: target.to_string(),
        }
    }

    #[test]
    fn test_workflow_error_policy_serde_roundtrip_and_rejection() {
        assert_eq!(WorkflowErrorPolicy::default(), WorkflowErrorPolicy::Stop);
        assert_eq!(
            serde_json::to_string(&WorkflowErrorPolicy::Stop).unwrap(),
            "\"stop\""
        );
        assert_eq!(
            serde_json::to_string(&WorkflowErrorPolicy::Continue).unwrap(),
            "\"continue\""
        );
        assert_eq!(
            serde_json::from_str::<WorkflowErrorPolicy>("\"continue\"").unwrap(),
            WorkflowErrorPolicy::Continue
        );
        assert!(serde_json::from_str::<WorkflowErrorPolicy>("\"retry_forever\"").is_err());
    }

    #[test]
    fn test_workflow_partial_legacy_json_deserialization_defaults() {
        let node: WorkflowNode =
            serde_json::from_str(r#"{"id":"n1","kind":"trigger_manual"}"#).unwrap();
        assert_eq!(node.id, "n1");
        assert_eq!(node.kind, "trigger_manual");
        assert!(node.label.is_empty());
        assert_eq!(node.x, 0.0);
        assert_eq!(node.y, 0.0);
        assert_eq!(node.config, serde_json::Value::Null);
        assert_eq!(node.on_error, WorkflowErrorPolicy::Stop);
        assert!(node.is_known_kind());
        assert!(node.is_trigger());

        let edge: WorkflowEdge = serde_json::from_str(r#"{"source":"n1","target":"n2"}"#).unwrap();
        assert!(edge.id.is_empty());
        assert_eq!(edge.source_port, "out");
        assert_eq!(edge.effective_source_port(), "out");
        assert!(edge.is_valid_source_port());

        let blank_port_edge: WorkflowEdge =
            serde_json::from_str(r#"{"source":"n1","source_port":"  ","target":"n2"}"#).unwrap();
        assert_eq!(blank_port_edge.effective_source_port(), "out");
        assert!(blank_port_edge.is_valid_source_port());

        let node_run: WorkflowNodeRun =
            serde_json::from_str(r#"{"node_id":"n1","status":"success"}"#).unwrap();
        assert_eq!(node_run.duration_ms, 0);
        assert!(node_run.summary.is_empty());
        assert!(node_run.error.is_none());
        assert_eq!(node_run.strm_created, 0);

        let run_rec: WorkflowRunRecord =
            serde_json::from_str(r#"{"id":"r1","workflow_id":"wf1","status":"running"}"#).unwrap();
        assert!(run_rec.workflow_name.is_empty());
        assert!(run_rec.trigger_source.is_empty());
        assert_eq!(run_rec.duration_ms, 0);
        assert!(run_rec.node_runs.is_empty());
    }

    #[test]
    fn test_workflow_node_kind_classification() {
        for trigger in KNOWN_WORKFLOW_TRIGGER_KINDS {
            let n = sample_node("t", trigger);
            assert!(n.is_known_kind());
            assert!(n.is_trigger());
        }
        for action in [
            "condition",
            "delay",
            "merge",
            "drive_pull_tree",
            "task_sync",
            "media_migrate",
            "http_request",
        ] {
            let n = sample_node("a", action);
            assert!(n.is_known_kind());
            assert!(!n.is_trigger());
        }
        let unknown = sample_node("u", "custom_future_node");
        assert!(!unknown.is_known_kind());
        assert!(!unknown.is_trigger());
    }

    #[test]
    fn test_workflow_definition_validate_model_invariants() {
        let mut wf: WorkflowDefinition = serde_json::from_str("{}").unwrap();
        assert!(wf.validate_model().is_ok());

        wf.nodes = vec![
            sample_node("n1", "trigger_manual"),
            sample_node("n2", "condition"),
            sample_node("n3", "task_sync"),
        ];
        wf.edges = vec![
            sample_edge("n1", "out", "n2"),
            sample_edge("n2", "true", "n3"),
        ];
        assert!(wf.validate_model().is_ok());

        // Blank source_port normalizes to "out" and passes validation.
        let mut blank_port = wf.clone();
        blank_port.edges[0].source_port = "   ".to_string();
        assert!(blank_port.validate_model().is_ok());

        // Empty node id is rejected.
        let mut empty_id = wf.clone();
        empty_id.nodes[0].id = "   ".to_string();
        assert!(empty_id.validate_model().is_err());

        // Duplicate node id is rejected.
        let mut dup_id = wf.clone();
        dup_id.nodes.push(sample_node("n1", "delay"));
        assert!(dup_id.validate_model().is_err());

        // Non-finite coordinates are rejected.
        let mut bad_coord = wf.clone();
        bad_coord.nodes[0].x = f64::NAN;
        assert!(bad_coord.validate_model().is_err());
        bad_coord.nodes[0].x = 0.0;
        bad_coord.nodes[0].y = f64::INFINITY;
        assert!(bad_coord.validate_model().is_err());

        // Self-loop edge is rejected.
        let mut self_loop = wf.clone();
        self_loop.edges.push(sample_edge("n1", "out", "n1"));
        assert!(self_loop.validate_model().is_err());

        // Dangling source or target is rejected.
        let mut dangling = wf.clone();
        dangling.edges.push(sample_edge("n1", "out", "missing"));
        assert!(dangling.validate_model().is_err());

        // Invalid source_port is rejected.
        let mut bad_port = wf.clone();
        bad_port.edges[1].source_port = "maybe".to_string();
        assert!(bad_port.validate_model().is_err());
    }
}
