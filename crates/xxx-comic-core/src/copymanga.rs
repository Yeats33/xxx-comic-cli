use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "copymanga",
    official_hosts: &["www.copymanga.tv", "copymanga.tv"],
    candidate_hosts: &["www.copymanga.site", "copymanga.site"],
    work_pattern: r"^https://(?:www\.)?copymanga\.(?:tv|site)/comic/(?P<id>[A-Za-z0-9_-]+)(?:/|[?#]|$)",
    chapter_pattern: r"^https://(?:www\.)?copymanga\.(?:tv|site)/comic/(?P<work>[A-Za-z0-9_-]+)/chapter/(?P<chapter>[A-Za-z0-9_-]+)(?:[/?#]|$)",
    fixture_url: "https://www.copymanga.tv/comic/example-work/",
    reason: "The confirmed CopyManga candidate hosts were not usable in the 2026-12-27 probe. .tv did not resolve, .site failed TLS verification, and the reachable copy20.com public API returned an empty search result while its home and catalog routes returned a server-upgrade page. No work, age, chapter, or image contract was accepted.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CopymangaAdapter;

impl CopymangaAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for CopymangaAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for CopymangaAdapter {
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
