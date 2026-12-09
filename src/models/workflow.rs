use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// ============================================================================
// Visual DAG Workflow Orchestration Models
// ============================================================================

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
    /// Core:    "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync"
    /// Ext:     "rclone_refresh" | "emby_refresh" | "notify_message" | "http_request"
    pub kind: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub on_error: WorkflowErrorPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowEdge {
    pub id: String,
    pub source: String,
    /// "out" | "true" | "false"
    #[serde(default = "default_workflow_port")]
    pub source_port: String,
    pub target: String,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNodeRun {
    pub node_id: String,
    pub label: String,
    pub kind: String,
    /// "success" | "failed" | "skipped"
    pub status: String,
    pub duration_ms: u128,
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
    pub workflow_name: String,
    pub trigger_source: String,
    /// "success" | "failed" | "partial"
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub duration_ms: u128,
    #[serde(default)]
    pub node_runs: Vec<WorkflowNodeRun>,
    #[serde(default)]
    pub summary: String,
}
