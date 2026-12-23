use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrmMode {
    Local,
    #[default]
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudLinkType {
    Alist,
    FastembyRedia,
    Custom,
    #[default]
    Cd2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaDownloadSource {
    LocalMount,
    #[default]
    DriveApi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaConflictPolicy {
    CloudOverwrite,
    LocalUpload,
    NewerWins,
    #[default]
    KeepLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaLocalOnlyPolicy {
    DeleteLocal,
    KeepUnlessCloudDeleted,
    UploadToCloud,
    #[default]
    KeepLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTriggerMode {
    FullTree,
    FullLocal,
    IncrementalApi,
    RealtimeWebhook,
}
