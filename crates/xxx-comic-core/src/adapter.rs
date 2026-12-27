use crate::model::{AdapterCapability, FetchPolicy};
use crate::report::ProbeReport;
use thiserror::Error;

pub trait ComicAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn matches_url(&self, url: &str) -> bool;
    fn capabilities(&self) -> Vec<AdapterCapability>;
    /// URL mode can require several API requests, independently of offline fixtures.
    fn live_site(&self) -> Option<&'static crate::live::LiveSite> {
        None
    }
    fn probe_html(
        &self,
        source_url: &str,
        html: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError>;
}

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("URL is not supported by adapter: {0}")]
    UnsupportedUrl(String),
    #[error("source did not contain required field: {0}")]
    MissingField(&'static str),
    #[error("source could not be parsed: {0}")]
    Parse(String),
    #[error("network is disabled by fetch policy")]
    NetworkDisabled,
    #[error("host is outside the fetch policy allow-list: {0}")]
    HostNotAllowed(String),
}
