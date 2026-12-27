use crate::adapter::{AdapterError, ComicAdapter};
use crate::model::{
    AdapterCapability, Edition, EvidenceKind, EvidenceRef, FetchPolicy, Metadata, Provenance, Work,
};
use crate::model_extra::{AdapterCapability as Capability, AdapterStatus};
use crate::report::{ProbeReport, ProbeStatus};
use regex::Regex;

/// The five candidate sites intentionally share only this site-neutral
/// execution shell. Each site module supplies its own URL and identifier
/// rules in `SiteDefinition`.
#[derive(Debug, Clone, Copy)]
pub struct SiteDefinition {
    pub id: &'static str,
    pub official_hosts: &'static [&'static str],
    pub candidate_hosts: &'static [&'static str],
    pub work_pattern: &'static str,
    pub chapter_pattern: &'static str,
    pub fixture_url: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ProbeOnlyAdapter {
    pub definition: SiteDefinition,
}

impl ProbeOnlyAdapter {
    pub const fn new(definition: SiteDefinition) -> Self {
        Self { definition }
    }

    pub fn extract_work_id(&self, url: &str) -> Option<String> {
        Regex::new(self.definition.work_pattern)
            .ok()?
            .captures(url)
            .and_then(|capture| capture.name("id").or_else(|| capture.name("slug_id")))
            .map(|value| value.as_str().to_string())
    }

    pub fn is_work_entry_url(&self, url: &str, work_id: &str) -> bool {
        self.matches_url(url) && self.extract_work_id(url).as_deref() == Some(work_id)
    }

    pub fn is_chapter_entry_url(&self, url: &str, work_id: &str) -> bool {
        Regex::new(self.definition.chapter_pattern)
            .ok()
            .and_then(|regex| regex.captures(url))
            .and_then(|capture| capture.name("work").or_else(|| capture.name("slug_work")))
            .map(|value| value.as_str() == work_id)
            .unwrap_or(false)
    }

    pub fn registration_status(&self) -> AdapterStatus {
        AdapterStatus::ProbeOnly
    }

    pub fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::IdentifyWork]
    }

    pub fn unavailable_report(
        &self,
        source_url: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.to_string()));
        }
        let work_id = self
            .extract_work_id(source_url)
            .ok_or(AdapterError::MissingField("site work id"))?;
        let evidence_kind = if policy.network_allowed {
            EvidenceKind::SourceResponse
        } else {
            EvidenceKind::OfflineFixture
        };
        let evidence_ref = if policy.network_allowed {
            format!("{}-metadata-probe", self.id())
        } else {
            format!("fixtures/adapters/{}.json", self.id())
        };
        let evidence = vec![EvidenceRef {
            kind: evidence_kind.clone(),
            reference: evidence_ref.clone(),
            fields_supported: vec!["work_id".into(), "url_boundary".into()],
        }];
        let provenance = Provenance {
            adapter_id: self.id().into(),
            source_url: source_url.into(),
            observed_at: None,
            evidence: evidence.clone(),
        };
        let work = Work {
            work_id: format!("{}:{work_id}", self.id()),
            title: None,
            metadata: Metadata::default(),
            provenance: provenance.clone(),
        };
        let edition = Edition {
            edition_id: format!("{}:{work_id}:probe", self.id()),
            work_id: work.work_id.clone(),
            label: Some("probe-only URL boundary".into()),
            language: None,
            chapters: Vec::new(),
            cover: None,
            metadata: Metadata::default(),
            provenance,
        };
        let mut report = ProbeReport::for_operation(
            self.id(),
            "adult_manga",
            "probe_html",
            ProbeStatus::Unavailable,
        );
        report.work = Some(work);
        report.edition = Some(edition);
        report.capabilities_used = self
            .capabilities()
            .into_iter()
            .map(|cap| format!("{cap:?}"))
            .collect();
        report.evidence.push(crate::report::ProbeEvidence {
            kind: evidence_kind,
            reference: evidence_ref,
            fields_supported: vec!["work_id".into(), "url_boundary".into()],
        });
        report.limitations.push(
            "Probe-only registration. HTML/API parsing, chapter enumeration, asset locators, downloads and exports are not implemented.".into(),
        );
        report.limitations.push(
            "No image bytes were requested, no script was executed, and no credentials were used."
                .into(),
        );
        report.errors.push(self.definition.reason.into());
        report.next_actions.push(
            "Keep this route unavailable until a separately reviewed, site-specific parser and fixture are added.".into(),
        );
        report.add_stage_receipt(
            "adapter",
            "probe_only_boundary",
            ProbeStatus::Unavailable,
            None,
        );
        Ok(report)
    }
}

impl ComicAdapter for ProbeOnlyAdapter {
    fn id(&self) -> &'static str {
        self.definition.id
    }

    fn matches_url(&self, url: &str) -> bool {
        Regex::new(self.definition.work_pattern)
            .map(|regex| regex.is_match(url))
            .unwrap_or(false)
    }

    fn capabilities(&self) -> Vec<AdapterCapability> {
        self.capabilities()
    }

    fn probe_html(
        &self,
        source_url: &str,
        _html: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        self.unavailable_report(source_url, policy)
    }
}
