use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "bilibili-manga",
    official_hosts: &["manga.bilibili.com"],
    candidate_hosts: &["www.bilibili.com"],
    work_pattern: r"^https://(?:manga\.)?bilibili\.com/detail/(?P<id>mc\d+|\d+)(?:[/?#]|$)",
    chapter_pattern: r"^https://(?:manga\.)?bilibili\.com/detail/(?P<work>mc\d+|\d+)/chapter/(?P<chapter>[A-Za-z0-9_-]+)(?:[/?#]|$)",
    fixture_url: "https://manga.bilibili.com/detail/mc12345",
    reason: "The 2026-12-27 public detail response is a JavaScript-required HTML shell with no static chapter or image locators. The visible ComicDetail route requires an ultra_sign request signature, while GetImageIndex is documented as requiring Cookie or app access_key. No login, token, script execution, or API bypass is allowed.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct BilibiliMangaAdapter;

impl BilibiliMangaAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for BilibiliMangaAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        // This type is zero-sized and only exists to keep the site identity explicit.
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for BilibiliMangaAdapter {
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
