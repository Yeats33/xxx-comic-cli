use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdapterCapability {
    IdentifyWork,
    IdentifyEdition,
    ListChapters,
    ListAssets,
    FetchMetadata,
    Search,
    DelegateToExistingCli,
    Download,
    Export,
}

/// Registration state is deliberately separate from probe result status. A
/// site can be registered as probe-only while an individual probe returns
/// `unavailable`, with the reason carried in the report.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AdapterStatus {
    Implemented,
    ProbeOnly,
    Blocked,
    Unavailable,
}
