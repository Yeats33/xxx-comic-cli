use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "hitomi",
    official_hosts: &["hitomi.la"],
    candidate_hosts: &["ltn.hitomi.la", "n.hitomi.la"],
    work_pattern: r"^https://hitomi\.la/(?:galleries/(?P<id>\d+)|doujinshi/[A-Za-z0-9_-]+-(?P<slug_id>\d+))\.html(?:[?#]|$)",
    chapter_pattern: r"^https://hitomi\.la/(?:galleries/(?P<work>\d+)|doujinshi/[A-Za-z0-9_-]+-(?P<slug_work>\d+))\.html(?:[?#]|$)",
    fixture_url: "https://hitomi.la/galleries/12345.html",
    reason: "The public Hitomi response is an empty gallery shell that loads /galleries/<id>.js and fills metadata and image locators through JavaScript. The static response has no explicit adult age boundary, so gallery API, hash derivation, and image construction remain blocked.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct HitomiAdapter;

impl HitomiAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for HitomiAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for HitomiAdapter {
    fn id(&self) -> &'static str {
        self.adapter().id()
    }
    fn matches_url(&self, url: &str) -> bool {
        self.adapter().matches_url(url)
    }
    fn capabilities(&self) -> Vec<AdapterCapability> {
        self.adapter().capabilities()
    }
    fn probe_html(
        &self,
        source_url: &str,
        html: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        self.adapter().probe_html(source_url, html, policy)
    }
}
