use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "manhuagui",
    official_hosts: &["www.manhuagui.com", "manhuagui.com"],
    candidate_hosts: &[],
    work_pattern: r"^https://(?:www\.)?manhuagui\.com/comic/(?P<id>[A-Za-z0-9_-]+)(?:/|[?#]|$)",
    chapter_pattern: r"^https://(?:www\.)?manhuagui\.com/comic/(?P<work>[A-Za-z0-9_-]+)/(?P<chapter>[A-Za-z0-9_-]+)\.html(?:[?#]|$)",
    fixture_url: "https://www.manhuagui.com/comic/12345/",
    reason: "The public work and chapter HTML expose identity and a 61-page boundary, but image locators are inside an obfuscated eval payload. The page also prohibits downloads, so script execution or image derivation is blocked.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct ManhuaguiAdapter;

impl ManhuaguiAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for ManhuaguiAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for ManhuaguiAdapter {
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
