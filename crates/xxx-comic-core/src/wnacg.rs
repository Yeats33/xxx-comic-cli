use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "wnacg",
    official_hosts: &["www.wnacg.com", "wnacg.com"],
    candidate_hosts: &[],
    work_pattern: r"^https://(?:www\.)?wnacg\.com/(?:photos-index-aid-|comic/)(?P<id>\d+)(?:\.html)?(?:[/?#]|$)",
    chapter_pattern: r"^https://(?:www\.)?wnacg\.com/photos-index-aid-(?P<work>\d+)-cid-(?P<chapter>\d+)(?:\.html)?(?:[/?#]|$)",
    fixture_url: "https://www.wnacg.com/photos-index-aid-12345.html",
    reason: "The public WNACG work, reader, and item responses are reachable as static HTML. Chapter image locators are embedded inside an inline mReader.initData JavaScript call, and the work response has no explicit adult or age declaration. Script execution is forbidden and the age boundary is therefore insufficient for download.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct WnacgAdapter;

impl WnacgAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for WnacgAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for WnacgAdapter {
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
