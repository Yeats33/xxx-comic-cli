use crate::model::{Edition, EvidenceKind, Work};
use serde::{Deserialize, Serialize};

pub const ADAPTER_CONTRACT_VERSION: &str = "find-book.adapter.v1";
pub const RECEIPT_CONTRACT_VERSION: &str = "find-book.receipt.v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct QualityMetadata {
    pub chapter_count: Option<u32>,
    pub page_count: Option<u32>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub image_resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Succeeded,
    Partial,
    NotFound,
    Unavailable,
    Failed,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbeEvidence {
    pub kind: EvidenceKind,
    #[serde(rename = "ref")]
    pub reference: String,
    pub fields_supported: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WritesReport {
    pub performed: bool,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockingReceipt {
    pub reason: String,
    pub url: String,
    pub http_status: Option<u16>,
    pub next_action: String,
    #[serde(default)]
    pub evidence: Vec<BlockingEvidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockingEvidence {
    pub kind: String,
    pub reference: String,
    pub detail: String,
}

impl WritesReport {
    pub fn none() -> Self {
        Self {
            performed: false,
            paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdapterExecutionReport {
    pub adapter_id: String,
    pub operation: String,
    pub status: ProbeStatus,
    pub entrypoint: String,
    pub exit_code: Option<i32>,
    pub stdout_summary: Option<String>,
    pub stderr_summary: Option<String>,
    pub authorized: bool,
    pub network_calls: u32,
    pub downloaded_bytes: u64,
    pub unvisited: Vec<String>,
    pub writes: WritesReport,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageReceipt {
    pub contract_version: String,
    pub phase: String,
    pub operation: String,
    pub status: ProbeStatus,
    pub adapter_id: String,
    pub exit_code: Option<i32>,
    pub writes: WritesReport,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbeReport {
    pub contract_version: String,
    pub adapter_id: String,
    pub category_id: String,
    pub operation: String,
    pub status: ProbeStatus,
    pub work: Option<Work>,
    pub edition: Option<Edition>,
    pub capabilities_used: Vec<String>,
    pub evidence: Vec<ProbeEvidence>,
    pub adapter_reports: Vec<AdapterExecutionReport>,
    pub stage_receipts: Vec<StageReceipt>,
    pub limitations: Vec<String>,
    pub errors: Vec<String>,
    pub next_actions: Vec<String>,
    pub blocking: Option<BlockingReceipt>,
    pub writes: WritesReport,
    #[serde(default)]
    pub quality: QualityMetadata,
}

impl ProbeReport {
    pub fn empty(adapter_id: &str, status: ProbeStatus) -> Self {
        Self::for_operation(adapter_id, "adult_manga", "probe_html", status)
    }

    pub fn for_operation(
        adapter_id: &str,
        category_id: &str,
        operation: &str,
        status: ProbeStatus,
    ) -> Self {
        let writes = WritesReport::none();
        Self {
            contract_version: ADAPTER_CONTRACT_VERSION.into(),
            adapter_id: adapter_id.into(),
            category_id: category_id.into(),
            operation: operation.into(),
            status: status.clone(),
            work: None,
            edition: None,
            capabilities_used: Vec::new(),
            evidence: Vec::new(),
            adapter_reports: Vec::new(),
            stage_receipts: vec![StageReceipt {
                contract_version: RECEIPT_CONTRACT_VERSION.into(),
                phase: "probe".into(),
                operation: operation.into(),
                status,
                adapter_id: adapter_id.into(),
                exit_code: None,
                writes: writes.clone(),
            }],
            limitations: Vec::new(),
            errors: Vec::new(),
            next_actions: Vec::new(),
            blocking: None,
            writes,
            quality: QualityMetadata::default(),
        }
    }

    /// Populate comparable counts from the edition and explicitly observed
    /// metadata. Unknown values remain absent instead of being inferred.
    pub fn refresh_quality(&mut self) {
        let Some(edition) = self.edition.as_ref() else {
            return;
        };
        if !edition.chapters.is_empty() {
            self.quality.chapter_count = Some(edition.chapters.len() as u32);
        }
        let observed_pages = edition
            .chapters
            .iter()
            .map(|chapter| chapter.pages.len() as u32)
            .sum::<u32>();
        if observed_pages > 0 {
            self.quality.page_count = Some(observed_pages);
        }
        for (key, target) in [
            ("page_count", &mut self.quality.page_count),
            ("chapter_count", &mut self.quality.chapter_count),
            ("image_width", &mut self.quality.image_width),
            ("image_height", &mut self.quality.image_height),
        ] {
            if target.is_none() {
                *target = edition
                    .metadata
                    .fields
                    .get(key)
                    .and_then(|value| value.parse::<u32>().ok());
            }
        }
        self.quality.image_resolution = edition.metadata.fields.get("image_resolution").cloned();
    }

    pub fn add_stage_receipt(
        &mut self,
        phase: &str,
        operation: &str,
        status: ProbeStatus,
        exit_code: Option<i32>,
    ) {
        self.stage_receipts.push(StageReceipt {
            contract_version: RECEIPT_CONTRACT_VERSION.into(),
            phase: phase.into(),
            operation: operation.into(),
            status,
            adapter_id: self.adapter_id.clone(),
            exit_code,
            writes: self.writes.clone(),
        });
    }
}

/// Explicit outer-router bridge. Adapter reports remain adapter.v1 objects.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LegacyV1Bridge {
    pub contract_version: String,
    pub source_contract_version: String,
    pub category: String,
    pub status: ProbeStatus,
    pub adapter_id: String,
    pub work: Option<Work>,
    pub edition: Option<Edition>,
    pub evidence: Vec<ProbeEvidence>,
    pub errors: Vec<String>,
}

impl ProbeReport {
    pub fn legacy_v1_bridge(&self) -> LegacyV1Bridge {
        LegacyV1Bridge {
            contract_version: "find-book.v1".into(),
            source_contract_version: self.contract_version.clone(),
            category: self.category_id.clone(),
            status: self.status.clone(),
            adapter_id: self.adapter_id.clone(),
            work: self.work.clone(),
            edition: self.edition.clone(),
            evidence: self.evidence.clone(),
            errors: self.errors.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adapter_contract_is_distinct_from_legacy_bridge() {
        let report = ProbeReport::empty("hanimeone", ProbeStatus::NotFound);
        assert_eq!(report.contract_version, "find-book.adapter.v1");
        assert_eq!(report.operation, "probe_html");
        assert_eq!(
            report.stage_receipts[0].contract_version,
            "find-book.receipt.v1"
        );
        let legacy = report.legacy_v1_bridge();
        assert_eq!(legacy.contract_version, "find-book.v1");
        assert_eq!(legacy.source_contract_version, "find-book.adapter.v1");
    }

    #[test]
    fn quality_refresh_keeps_unknown_dimensions_unknown() {
        let mut report = ProbeReport::empty("wnacg", ProbeStatus::Succeeded);
        report.edition = Some(Edition {
            edition_id: "wnacg:123:web".into(),
            work_id: "wnacg:123".into(),
            label: None,
            language: None,
            chapters: Vec::new(),
            cover: None,
            metadata: crate::model::Metadata::default(),
            provenance: crate::model::Provenance {
                adapter_id: "wnacg".into(),
                source_url: "https://www.wnacg.com/photos-index-aid-123.html".into(),
                observed_at: None,
                evidence: Vec::new(),
            },
        });
        report.refresh_quality();
        assert_eq!(report.quality.chapter_count, None);
        assert_eq!(report.quality.page_count, None);
        assert_eq!(report.quality.image_width, None);
        assert_eq!(report.quality.image_height, None);
    }
}
