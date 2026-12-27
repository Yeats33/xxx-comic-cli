//! Shared URL-mode plumbing. Only site modules know about API requests and page layouts.
use crate::{
    download::{
        download_with_headers, public_locator, DownloadError, DownloadManifest, DownloadRequest,
        PublicHttpClient,
    },
    model::*,
    probe_only::{ProbeOnlyAdapter, SiteDefinition},
    report::{ProbeEvidence, ProbeReport, ProbeStatus},
};
use reqwest::header::{HeaderMap, HeaderValue};
use std::time::Duration;

pub(crate) fn capabilities() -> Vec<AdapterCapability> {
    use AdapterCapability::*;
    vec![
        IdentifyWork,
        IdentifyEdition,
        FetchMetadata,
        ListChapters,
        ListAssets,
        Download,
        Export,
        Search,
    ]
}

pub struct LiveSite {
    pub(crate) definition: SiteDefinition,
    pub(crate) api_hosts: &'static [&'static str],
    pub(crate) api_host_env: Option<&'static str>,
    pub(crate) image_host_env: Option<&'static str>,
    pub(crate) image_hosts: &'static [&'static str],
    pub(crate) image_headers: fn(&str) -> HeaderMap,
    pub(crate) concurrency: usize,
    pub(crate) delay_ms: u64,
    pub(crate) credential: Option<&'static str>,
    pub(crate) resolve: fn(&mut Session, &str) -> Result<Book, String>,
}

pub(crate) struct Book {
    pub metadata: Metadata,
    pub chapters: Vec<Entry>,
}
pub(crate) struct Entry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub images: Vec<String>,
}
impl Entry {
    pub fn new(id: impl ToString, title: impl Into<String>, url: String) -> Self {
        Self {
            id: id.to_string(),
            title: title.into(),
            url,
            images: vec![],
        }
    }
}

type ApiRequest = dyn Fn(&str, &HeaderMap, Option<&str>) -> Result<(u16, String), DownloadError>;
pub(crate) struct Session {
    client: Box<ApiRequest>,
    pub api_host: String,
    pub source: String,
    pub chapter: Option<String>,
    pub limit: Option<usize>,
    pub credential: Option<String>,
    pub endpoint: String,
    pub status: Option<u16>,
    evidence: Vec<EvidenceRef>,
}
impl Session {
    #[cfg(test)]
    pub(crate) fn scripted(client: Box<ApiRequest>) -> Self {
        Self {
            client,
            api_host: "api.example.org".into(),
            source: String::new(),
            chapter: None,
            limit: Some(2),
            credential: None,
            endpoint: String::new(),
            status: None,
            evidence: vec![],
        }
    }

    pub fn request(
        &mut self,
        url: &str,
        headers: &HeaderMap,
        body: Option<&str>,
    ) -> Result<String, String> {
        self.endpoint = public_locator(url);
        self.status = None;
        let (status, text) = (self.client)(url, headers, body).map_err(|err| {
            if let DownloadError::HttpStatus { status } = err {
                self.status = Some(status)
            }
            err.to_string()
        })?;
        self.status = Some(status);
        if status != 200 {
            return Err(format!("API HTTP {status}"));
        }
        if !self.evidence.iter().any(|e| e.reference == self.endpoint) {
            self.evidence.push(EvidenceRef {
                kind: EvidenceKind::SourceResponse,
                reference: self.endpoint.clone(),
                fields_supported: vec!["source_response".into()],
            });
        }
        Ok(text)
    }
    pub fn select<'a>(&self, entries: &'a mut [Entry]) -> Result<&'a mut Entry, String> {
        entries
            .iter_mut()
            .find(|c| self.chapter.as_ref().is_none_or(|id| id == &c.id))
            .ok_or_else(|| "No matching chapter in the work".into())
    }
}

pub(crate) fn secret(value: &str) -> Result<HeaderValue, String> {
    let mut header = HeaderValue::from_str(value).map_err(|_| "Invalid credential header")?;
    header.set_sensitive(true);
    Ok(header)
}

pub(crate) fn referer(url: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(url) {
        headers.insert("referer", value);
    }
    headers
}

#[derive(Debug)]
pub struct LiveError {
    pub message: String,
    pub endpoint: String,
    pub status: Option<u16>,
    pub next_action: &'static str,
}

/// Keep signed locators in memory separately from serializable reports.
pub struct Resolution {
    pub report: ProbeReport,
    pub pages: Vec<crate::download::DownloadPage>,
}

fn configured_host(key: Option<&str>) -> Result<Option<String>, String> {
    let Some(key) = key else { return Ok(None) };
    let Ok(value) = std::env::var(key) else {
        return Ok(None);
    };
    let host = value.trim().to_ascii_lowercase();
    if host.is_empty() {
        return Ok(None);
    }
    if !host.contains('.')
        || host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        || !matches!(reqwest::Url::parse(&format!("https://{host}/")).ok().and_then(|u|u.domain().map(str::to_string)),Some(name) if name==host)
    {
        return Err(format!("Expected a bare HTTPS DNS hostname for {key}"));
    }
    Ok(Some(host))
}

impl LiveSite {
    pub fn discover(
        &self,
        source: &str,
        operation: &str,
        limit: Option<usize>,
    ) -> Result<Resolution, LiveError> {
        let boundary = ProbeOnlyAdapter::new(self.definition);
        let source = public_locator(source);
        let failure = |message: String| LiveError {
            message,
            endpoint: source.clone(),
            status: None,
            next_action: self.definition.reason,
        };
        let id = boundary
            .extract_work_id(&source)
            .ok_or_else(|| failure("Unsupported work URL".into()))?;
        let chapter = regex::Regex::new(self.definition.chapter_pattern)
            .expect("static URL pattern")
            .captures(&source)
            .and_then(|captures| captures.name("chapter"))
            .map(|m| m.as_str().to_owned());
        let credential = self
            .credential
            .and_then(|name| std::env::var(name).ok())
            .filter(|s| !s.is_empty());
        let api_host = configured_host(self.api_host_env).map_err(failure)?;
        let mut policy =
            FetchPolicy::public_metadata_probe(api_host.as_deref().unwrap_or(self.api_hosts[0]));
        if api_host.is_none() {
            policy.allowed_hosts = self.api_hosts.iter().map(|s| s.to_string()).collect();
        }
        let api_host = policy.allowed_hosts[0].clone();
        policy.credentials_allowed = credential.is_some();
        policy.min_delay_ms = 300;
        policy.max_requests = 512;
        let client = PublicHttpClient::configured(
            policy,
            3,
            Duration::from_secs(10),
            HeaderMap::new(),
            false,
        )
        .map_err(|e| failure(e.to_string()))?;
        let mut session = Session {
            client: Box::new(move |url, headers, body| client.api_text(url, headers, body)),
            api_host,
            source: source.clone(),
            chapter,
            limit,
            credential,
            endpoint: source.clone(),
            status: None,
            evidence: vec![],
        };
        let mut book = (self.resolve)(&mut session, &id).map_err(|message| LiveError {
            message,
            endpoint: session.endpoint.clone(),
            status: session.status,
            next_action: self.definition.reason,
        })?;
        if book
            .metadata
            .title
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
            || book.chapters.is_empty()
        {
            return Err(failure("Missing work title or chapters".into()));
        }
        if session.chapter.is_some() {
            session.select(&mut book.chapters).map_err(failure)?;
        }
        let adapter = self.definition.id;
        let mut report =
            ProbeReport::for_operation(adapter, "adult_manga", operation, ProbeStatus::Succeeded);
        report.evidence = session
            .evidence
            .iter()
            .map(|r| ProbeEvidence {
                kind: r.kind.clone(),
                reference: r.reference.clone(),
                fields_supported: r.fields_supported.clone(),
            })
            .collect();
        let provenance = Provenance {
            adapter_id: adapter.into(),
            source_url: source.clone(),
            observed_at: None,
            evidence: session.evidence,
        };
        let work_id = format!("{adapter}:{id}");
        report.work = Some(Work {
            work_id: work_id.clone(),
            title: book.metadata.title.clone(),
            metadata: book.metadata.clone(),
            provenance: provenance.clone(),
        });
        report.capabilities_used = vec![
            "IdentifyWork".into(),
            "IdentifyEdition".into(),
            "FetchMetadata".into(),
            "ListChapters".into(),
        ];
        let mut chapters = vec![];
        let mut pages = vec![];
        for (index, entry) in book.chapters.into_iter().enumerate() {
            let chapter_id = format!("{work_id}:{}", entry.id);
            let mut chapter = Chapter {
                chapter_id: chapter_id.clone(),
                ordinal: Some(index as u32 + 1),
                title: Some(entry.title),
                entry_url: entry.url.clone(),
                pages: vec![],
                provenance: provenance.clone(),
            };
            for (i, locator) in entry
                .images
                .into_iter()
                .take(limit.unwrap_or(0))
                .enumerate()
            {
                self.check_image(&locator).map_err(failure)?;
                let ordinal = i as u32 + 1;
                let page_id = format!("{chapter_id}:{ordinal}");
                let clean = public_locator(&locator);
                let media_type = match clean
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "png" => Some("image/png".into()),
                    "webp" => Some("image/webp".into()),
                    "gif" => Some("image/gif".into()),
                    "jpg" | "jpeg" => Some("image/jpeg".into()),
                    _ => None,
                };
                pages.push(crate::download::DownloadPage {
                    page_id: page_id.clone(),
                    chapter_id: chapter_id.clone(),
                    ordinal,
                    locator,
                    fallback_locator: None,
                    source_url: entry.url.clone(),
                    media_type: media_type.clone(),
                    provenance: provenance.clone(),
                });
                chapter.pages.push(Page {
                    page_id: page_id.clone(),
                    ordinal,
                    entry_url: entry.url.clone(),
                    assets: vec![Asset {
                        asset_id: format!("{page_id}:image"),
                        kind: AssetKind::Image,
                        locator: clean,
                        fallback_locator: None,
                        media_type,
                        provenance: provenance.clone(),
                    }],
                    provenance: provenance.clone(),
                });
            }
            chapters.push(chapter);
        }
        if limit.is_some() && pages.is_empty() {
            return Err(failure("Chapter returned no images".into()));
        }
        if !pages.is_empty() {
            report.capabilities_used.push("ListAssets".into());
        }
        report.edition = Some(Edition {
            edition_id: format!("{work_id}:web"),
            work_id,
            label: Some("Web".into()),
            language: book.metadata.language.clone(),
            chapters,
            cover: None,
            metadata: book.metadata,
            provenance,
        });
        Ok(Resolution { report, pages })
    }

    fn check_image(&self, url: &str) -> Result<(), String> {
        let parsed = reqwest::Url::parse(url).map_err(|_| "Invalid CDN URL")?;
        let host = parsed.host_str().ok_or("Missing CDN host")?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
            || (configured_host(self.image_host_env)?.as_deref() != Some(host)
                && !self
                    .image_hosts
                    .iter()
                    .any(|domain| host == *domain || host.ends_with(&format!(".{domain}"))))
        {
            return Err(format!("Unapproved image host or URL scheme for {host}"));
        }
        Ok(())
    }

    pub fn download(
        &self,
        mut request: DownloadRequest,
    ) -> Result<DownloadManifest, DownloadError> {
        if !request.policy.network_allowed {
            return Err(DownloadError::NetworkDisabled);
        }
        for page in &request.pages {
            self.check_image(&page.locator)
                .map_err(DownloadError::HostNotAllowed)?;
        }
        let source = request
            .source_provenance
            .first()
            .map(|p| p.source_url.as_str())
            .unwrap_or_default();
        request.policy.allowed_hosts = self.image_hosts.iter().map(|s| s.to_string()).collect();
        if let Some(extra) =
            configured_host(self.image_host_env).map_err(DownloadError::HostNotAllowed)?
        {
            request.policy.allowed_hosts.push(extra);
        }
        request.policy.credentials_allowed = false;
        request.policy.max_requests = request
            .pages
            .len()
            .saturating_mul(request.retries.saturating_add(1))
            .min(u32::MAX as usize) as u32;
        request.policy.max_body_bytes = 32 * 1024 * 1024;
        request.policy.min_delay_ms = self.delay_ms;
        request.max_concurrency = request.max_concurrency.min(self.concurrency);
        let headers = (self.image_headers)(source);
        download_with_headers(request, headers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ComicAdapter;
    #[test]
    fn allowed_images_are_https_and_host_scoped() {
        let site = crate::wnacg::WnacgAdapter.live_site().unwrap();
        assert!(site
            .check_image("https://img1.qy0.ru/data/image.jpg")
            .is_ok());
        for url in [
            "https://qy0.ru.example.org/data",
            "https://user@img1.qy0.ru/data",
            "file:///tmp/image.png",
            "http://img1.qy0.ru/",
            "https://img1.qy0.ru:8080/",
        ] {
            assert!(site.check_image(url).is_err());
        }
    }

    #[test]
    fn credentials_require_explicit_policy_and_exact_host() {
        let mut headers = HeaderMap::new();
        headers.insert("cookie", secret("test").unwrap());
        assert!(secret("invalid\nheader").is_err());
        let mut policy = FetchPolicy::offline();
        policy.allowed_hosts.push("example.org".into());
        for credentials in [false, true] {
            policy.credentials_allowed = credentials;
            let client = PublicHttpClient::new(policy.clone(), 0, Duration::from_secs(1)).unwrap();
            let denied = if credentials {
                "https://other.example.org/"
            } else {
                "https://example.org/"
            };
            assert!(matches!(
                client.api_text(denied, &headers, None),
                Err(DownloadError::HostNotAllowed(_))
            ));
        }
    }
}
