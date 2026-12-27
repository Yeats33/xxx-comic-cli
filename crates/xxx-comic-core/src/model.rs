pub use crate::model_extra::AdapterCapability;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Work {
    pub work_id: String,
    pub title: Option<String>,
    pub metadata: Metadata,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Edition {
    pub edition_id: String,
    pub work_id: String,
    pub label: Option<String>,
    pub language: Option<String>,
    pub chapters: Vec<Chapter>,
    pub cover: Option<Asset>,
    pub metadata: Metadata,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Chapter {
    pub chapter_id: String,
    pub ordinal: Option<u32>,
    pub title: Option<String>,
    pub entry_url: String,
    pub pages: Vec<Page>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Page {
    pub page_id: String,
    pub ordinal: u32,
    pub entry_url: String,
    pub assets: Vec<Asset>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Asset {
    pub asset_id: String,
    pub kind: AssetKind,
    pub locator: String,
    #[serde(default)]
    pub fallback_locator: Option<String>,
    pub media_type: Option<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Cover,
    Unknown,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Metadata {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub tags: Vec<String>,
    pub description: Option<String>,
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Provenance {
    pub adapter_id: String,
    pub source_url: String,
    pub observed_at: Option<String>,
    pub evidence: Vec<EvidenceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceRef {
    pub kind: EvidenceKind,
    pub reference: String,
    pub fields_supported: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    UserInput,
    SourceResponse,
    OfflineFixture,
    CommandCheck,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FetchPolicy {
    pub network_allowed: bool,
    pub credentials_allowed: bool,
    pub respect_robots: bool,
    pub max_requests: u32,
    pub min_delay_ms: u64,
    pub max_body_bytes: usize,
    pub allowed_hosts: Vec<String>,
}

impl FetchPolicy {
    pub fn offline() -> Self {
        Self {
            network_allowed: false,
            credentials_allowed: false,
            respect_robots: true,
            max_requests: 0,
            min_delay_ms: 1_000,
            max_body_bytes: 2 * 1024 * 1024,
            allowed_hosts: Vec::new(),
        }
    }

    pub fn public_metadata_probe(host: &str) -> Self {
        Self {
            network_allowed: true,
            credentials_allowed: false,
            respect_robots: true,
            max_requests: 2,
            min_delay_ms: 1_500,
            max_body_bytes: 4 * 1024 * 1024,
            allowed_hosts: vec![host.to_string()],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportTarget {
    Cbz,
    Epub,
    Pdf,
    ReadestInbox,
}
