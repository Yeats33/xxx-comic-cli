use crate::model::{ExportTarget, FetchPolicy};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadPlan {
    pub edition_id: String,
    pub tasks: Vec<FetchTask>,
    pub policy: FetchPolicy,
    pub export_target: Option<ExportTarget>,
    pub writes_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FetchTask {
    pub task_id: String,
    pub page_id: String,
    pub asset_id: String,
    pub locator: String,
    pub ordinal: u32,
}

impl DownloadPlan {
    pub fn metadata_only(edition_id: String, policy: FetchPolicy) -> Self {
        Self {
            edition_id,
            tasks: Vec::new(),
            policy,
            export_target: None,
            writes_allowed: false,
        }
    }
}
