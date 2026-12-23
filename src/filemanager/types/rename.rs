use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmRenameTemplateToken {
    /// "field" | "text"
    pub kind: String,
    pub value: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameRule {
    /// "template" | "replace" | "affix" | "episode" | "sequence"
    pub mode: String,
    #[serde(default)]
    pub find: String,
    #[serde(default)]
    pub replace: String,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub include_ext: bool,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub trim_start: usize,
    #[serde(default)]
    pub trim_end: usize,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub ep_offset: i32,
    #[serde(default = "super::defaults::default_ep_pad")]
    pub ep_pad: usize,
    #[serde(default)]
    pub keep_tags: bool,
    #[serde(default = "super::defaults::default_seq_start")]
    pub start_num: usize,
    #[serde(default = "super::defaults::default_seq_step")]
    pub step: usize,
    #[serde(default = "super::defaults::default_seq_template")]
    pub template: String,
    #[serde(default)]
    pub template_tokens: Vec<FmRenameTemplateToken>,
    #[serde(default)]
    pub field_overrides: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameItemInput {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub parent_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenamePreviewReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub items: Vec<FmBatchRenameItemInput>,
    pub rule: FmBatchRenameRule,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmBatchRenamePreviewRow {
    pub id: String,
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameExecuteReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub items: Vec<FmBatchRenamePreviewRow>,
}
