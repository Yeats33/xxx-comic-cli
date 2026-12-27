//! Public HTTP downloading, image validation and reproducible manifests.
use crate::model::{EvidenceKind, EvidenceRef, FetchPolicy, Provenance};
use regex::Regex;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const DOWNLOAD_MANIFEST_VERSION: &str = "xxx-comic.download-manifest.v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadPage {
    pub page_id: String,
    pub chapter_id: String,
    pub ordinal: u32,
    pub locator: String,
    /// The source locator before a site-specific normalization step. This is
    /// only used for tightly scoped, same-page fallback handling.
    #[serde(default)]
    pub fallback_locator: Option<String>,
    pub source_url: String,
    pub media_type: Option<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub edition_id: String,
    pub source_provenance: Vec<Provenance>,
    pub pages: Vec<DownloadPage>,
    pub output_dir: PathBuf,
    pub policy: FetchPolicy,
    pub retries: usize,
    pub max_concurrency: usize,
    pub timeout: Duration,
    pub resume: bool,
    pub cancellation: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl DownloadRequest {
    pub fn offline(
        edition_id: impl Into<String>,
        pages: Vec<DownloadPage>,
        output_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            edition_id: edition_id.into(),
            source_provenance: Vec::new(),
            pages,
            output_dir: output_dir.into(),
            policy: FetchPolicy::offline(),
            retries: 0,
            max_concurrency: 1,
            timeout: Duration::from_secs(30),
            resume: true,
            cancellation: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageValidation {
    pub media_type: String,
    pub signature: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageReceipt {
    pub page_id: String,
    pub chapter_id: String,
    pub ordinal: u32,
    pub locator: String,
    pub relative_path: Option<String>,
    pub sha256: Option<String>,
    pub bytes: u64,
    pub attempts: u32,
    pub validation: Option<ImageValidation>,
    pub error: Option<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompletenessReceipt {
    pub expected_pages: usize,
    pub downloaded_pages: usize,
    pub failed_pages: Vec<String>,
    pub duplicate_pages: Vec<String>,
    pub missing_ordinals: Vec<u32>,
    pub ordered: bool,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadManifest {
    pub contract_version: String,
    pub edition_id: String,
    pub generated_at: String,
    pub source_provenance: Vec<Provenance>,
    pub pages: Vec<PageReceipt>,
    pub completeness: CompletenessReceipt,
    pub cancelled: bool,
    pub output_dir: String,
}

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("network is disabled by fetch policy")]
    NetworkDisabled,
    #[error("URL is outside the fetch policy allow-list: {0}")]
    HostNotAllowed(String),
    #[error("request failed after {attempts} attempts: {message}")]
    Request { attempts: u32, message: String },
    #[error("HTTP status {status}")]
    HttpStatus { status: u16 },
    #[error("response body exceeds policy limit")]
    BodyTooLarge,
    #[error("image validation failed: {0}")]
    InvalidImage(String),
    #[error("output path is invalid: {0}")]
    OutputPath(String),
    #[error("cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
struct FetchResponse {
    status: u16,
    media_type: Option<String>,
    body: Vec<u8>,
    attempts: u32,
    final_url: String,
}

/// A public response returned to the discovery layer. The body is kept in
/// memory and is never written by the HTTP client.
#[derive(Debug, Clone)]
pub struct PublicResponse {
    pub status: u16,
    pub media_type: Option<String>,
    pub body: Vec<u8>,
    pub final_url: String,
}

#[derive(Clone)]
pub struct PublicHttpClient {
    client: reqwest::blocking::Client,
    policy: FetchPolicy,
    retries: usize,
    last_request: Arc<Mutex<Option<Instant>>>,
    request_count: Arc<Mutex<u32>>,
}

impl PublicHttpClient {
    pub fn new(
        policy: FetchPolicy,
        retries: usize,
        timeout: Duration,
    ) -> Result<Self, DownloadError> {
        Self::configured(policy, retries, timeout, HeaderMap::new(), true)
    }

    pub(crate) fn configured(
        policy: FetchPolicy,
        retries: usize,
        timeout: Duration,
        headers: HeaderMap,
        redirects: bool,
    ) -> Result<Self, DownloadError> {
        let allowed_hosts = policy.allowed_hosts.clone();
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                let allowed = attempt.url().host_str().is_some_and(|host| {
                    allowed_hosts
                        .iter()
                        .any(|value| host == value || host.ends_with(&format!(".{value}")))
                });
                if !redirects
                    || attempt.previous().len() >= 5
                    || !allowed
                    || (attempt
                        .previous()
                        .first()
                        .is_some_and(|url| url.scheme() == "https")
                        && attempt.url().scheme() != "https")
                {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .user_agent("xxx-comic-cli/0.1")
            .default_headers(headers)
            .build()
            .map_err(|error| DownloadError::Request {
                attempts: 0,
                message: error.to_string(),
            })?;
        Ok(Self {
            client,
            policy,
            retries,
            last_request: Arc::new(Mutex::new(None)),
            request_count: Arc::new(Mutex::new(0)),
        })
    }

    fn host_allowed(&self, url: &reqwest::Url) -> bool {
        url.host_str().is_some_and(|host| {
            self.policy
                .allowed_hosts
                .iter()
                .any(|allowed| host == allowed || host.ends_with(&format!(".{allowed}")))
        })
    }

    fn wait_for_rate_limit(&self) {
        let mut last = self.last_request.lock().expect("rate limit mutex poisoned");
        if let Some(previous) = *last {
            let wait =
                Duration::from_millis(self.policy.min_delay_ms).saturating_sub(previous.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
        }
        *last = Some(Instant::now());
    }

    fn fetch(&self, locator: &str) -> Result<FetchResponse, DownloadError> {
        self.fetch_with(locator, &HeaderMap::new(), None)
    }

    pub(crate) fn api_text(
        &self,
        locator: &str,
        headers: &HeaderMap,
        json: Option<&str>,
    ) -> Result<(u16, String), DownloadError> {
        let permitted = reqwest::Url::parse(locator).is_ok_and(|u| {
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.port().is_none()
                && u.host_str()
                    .is_some_and(|h| self.policy.allowed_hosts.iter().any(|item| item == h))
        });
        if !permitted
            || (!self.policy.credentials_allowed
                && (headers.contains_key("cookie") || headers.contains_key("authorization")))
        {
            return Err(DownloadError::HostNotAllowed(
                "API request denied by policy".into(),
            ));
        }
        let response = self.fetch_with(locator, headers, json)?;
        Ok((
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        ))
    }

    fn fetch_with(
        &self,
        locator: &str,
        headers: &HeaderMap,
        json: Option<&str>,
    ) -> Result<FetchResponse, DownloadError> {
        if locator.starts_with("file://") {
            let path = locator.trim_start_matches("file://");
            let body = fs::read(path)?;
            if body.len() > self.policy.max_body_bytes {
                return Err(DownloadError::BodyTooLarge);
            }
            return Ok(FetchResponse {
                status: 200,
                media_type: None,
                body,
                attempts: 1,
                final_url: locator.to_string(),
            });
        }
        if !self.policy.network_allowed {
            return Err(DownloadError::NetworkDisabled);
        }
        let url = reqwest::Url::parse(locator).map_err(|error| DownloadError::Request {
            attempts: 0,
            message: error.to_string(),
        })?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(DownloadError::Request {
                attempts: 0,
                message: format!("unsupported URL scheme {}", url.scheme()),
            });
        }
        if !self.host_allowed(&url) {
            return Err(DownloadError::HostNotAllowed(
                url.host_str().unwrap_or_default().into(),
            ));
        }
        let max_attempts = self.retries.saturating_add(1);
        let mut last_error = String::new();
        for attempt in 1..=max_attempts {
            {
                let mut count = self
                    .request_count
                    .lock()
                    .expect("request count mutex poisoned");
                if *count >= self.policy.max_requests {
                    return Err(DownloadError::Request {
                        attempts: attempt.saturating_sub(1) as u32,
                        message: format!(
                            "request limit {} reached by fetch policy",
                            self.policy.max_requests
                        ),
                    });
                }
                *count = count.saturating_add(1);
            }
            self.wait_for_rate_limit();
            let request = match json {
                Some(body) => self.client.post(url.clone()).body(body.to_owned()),
                None => self.client.get(url.clone()),
            };
            match request.headers(headers.clone()).send() {
                Ok(response) => {
                    let status = response.status().as_u16();
                    if !(200..300).contains(&status) {
                        last_error = format!("HTTP status {status}");
                        if attempt < max_attempts && (status >= 500 || matches!(status, 408 | 429))
                        {
                            thread::sleep(retry_delay(attempt));
                            continue;
                        }
                        return Err(DownloadError::HttpStatus { status });
                    }
                    let media_type = response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|value| value.to_str().ok())
                        .map(|value| {
                            value
                                .split(';')
                                .next()
                                .unwrap_or(value)
                                .trim()
                                .to_ascii_lowercase()
                        });
                    let final_url = response.url().to_string();
                    let mut body = Vec::new();
                    response
                        .take((self.policy.max_body_bytes + 1) as u64)
                        .read_to_end(&mut body)?;
                    if body.len() > self.policy.max_body_bytes {
                        return Err(DownloadError::BodyTooLarge);
                    }
                    return Ok(FetchResponse {
                        status,
                        media_type,
                        body,
                        attempts: attempt as u32,
                        final_url,
                    });
                }
                Err(error) => {
                    last_error = if error.is_timeout() {
                        "request timed out".to_string()
                    } else {
                        error.without_url().to_string()
                    };
                    if attempt < max_attempts {
                        thread::sleep(retry_delay(attempt));
                    }
                }
            }
        }
        Err(DownloadError::Request {
            attempts: max_attempts as u32,
            message: last_error,
        })
    }

    pub fn fetch_public(&self, locator: &str) -> Result<PublicResponse, DownloadError> {
        let response = self.fetch(locator)?;
        Ok(PublicResponse {
            status: response.status,
            media_type: response.media_type,
            body: response.body,
            final_url: response.final_url,
        })
    }
}

fn retry_delay(attempt: usize) -> Duration {
    Duration::from_millis(
        (100_u64.saturating_mul(2_u64.saturating_pow(attempt.min(6) as u32))).min(2_000),
    )
}

pub fn validate_image(
    status: u16,
    media_type: Option<&str>,
    body: &[u8],
    max_bytes: usize,
) -> Result<ImageValidation, DownloadError> {
    if !(200..300).contains(&status) {
        return Err(DownloadError::HttpStatus { status });
    }
    if body.is_empty() || body.len() > max_bytes {
        return Err(DownloadError::InvalidImage(
            "empty or oversized body".into(),
        ));
    }
    let (signature, inferred) = if body.starts_with(&[0xff, 0xd8, 0xff]) {
        ("jpeg", "image/jpeg")
    } else if body.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if body.starts_with(b"GIF87a") || body.starts_with(b"GIF89a") {
        ("gif", "image/gif")
    } else if body.len() >= 12 && &body[..4] == b"RIFF" && &body[8..12] == b"WEBP" {
        ("webp", "image/webp")
    } else {
        return Err(DownloadError::InvalidImage("unknown file signature".into()));
    };
    if let Some(mime) = media_type {
        let mime = mime
            .split(';')
            .next()
            .unwrap_or(mime)
            .trim()
            .to_ascii_lowercase();
        if !mime.starts_with("image/") {
            return Err(DownloadError::InvalidImage(format!("MIME is {mime}")));
        }
        if mime != inferred && !(signature == "jpg" && mime == "image/jpeg") {
            return Err(DownloadError::InvalidImage(format!(
                "MIME {mime} does not match {inferred}"
            )));
        }
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(body))
        .with_guessed_format()
        .map_err(|error| DownloadError::InvalidImage(error.to_string()))?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|error| DownloadError::InvalidImage(error.to_string()))?;
    if width == 0 || height == 0 {
        return Err(DownloadError::InvalidImage("zero dimensions".into()));
    }
    Ok(ImageValidation {
        media_type: inferred.into(),
        signature: signature.into(),
        bytes: body.len() as u64,
        width,
        height,
    })
}

pub fn sha256_hex(body: &[u8]) -> String {
    hex::encode(Sha256::digest(body))
}

pub fn download(request: DownloadRequest) -> Result<DownloadManifest, DownloadError> {
    download_with_headers(request, HeaderMap::new())
}

pub(crate) fn download_with_headers(
    request: DownloadRequest,
    headers: HeaderMap,
) -> Result<DownloadManifest, DownloadError> {
    if request.pages.is_empty() {
        return Err(DownloadError::InvalidImage("no pages selected".into()));
    }
    if request.output_dir.as_os_str().is_empty() {
        return Err(DownloadError::OutputPath(
            "output directory is empty".into(),
        ));
    }
    fs::create_dir_all(&request.output_dir)?;
    let mut policy = request.policy.clone();
    if policy
        .allowed_hosts
        .iter()
        .any(|host| host == "i2.nhentai.net")
        && request.pages.iter().any(|page| {
            page.fallback_locator
                .as_deref()
                .is_some_and(|fallback| safe_nhentai_thumbnail_pair(&page.locator, fallback))
        })
        && !policy
            .allowed_hosts
            .iter()
            .any(|host| host == "t2.nhentai.net")
    {
        policy.allowed_hosts.push("t2.nhentai.net".into());
    }
    let client = Arc::new(PublicHttpClient::configured(
        policy,
        request.retries,
        request.timeout,
        headers,
        true,
    )?);
    let queue = Arc::new(Mutex::new(VecDeque::from(request.pages.clone())));
    let results = Arc::new(Mutex::new(Vec::<PageReceipt>::new()));
    let cancelled = request
        .cancellation
        .unwrap_or_else(|| Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let worker_count = request
        .max_concurrency
        .max(1)
        .min(request.pages.len().max(1));
    thread::scope(|scope| {
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let results = Arc::clone(&results);
            let client = Arc::clone(&client);
            let cancelled = Arc::clone(&cancelled);
            let output_dir = request.output_dir.clone();
            let resume = request.resume;
            scope.spawn(move || loop {
                if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let Some(page) = queue.lock().expect("download queue poisoned").pop_front() else {
                    break;
                };
                let receipt = download_one(&client, &page, &output_dir, resume, &cancelled);
                if receipt.error.as_deref() == Some("cancelled") {
                    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                results
                    .lock()
                    .expect("download results poisoned")
                    .push(receipt);
            });
        }
    });
    let mut pages = Arc::try_unwrap(results)
        .map_err(|_| DownloadError::OutputPath("result collection still in use".into()))?
        .into_inner()
        .map_err(|_| DownloadError::OutputPath("result mutex poisoned".into()))?;
    let mut page_order = BTreeMap::new();
    for (index, page) in request.pages.iter().enumerate() {
        page_order.entry(page.page_id.clone()).or_insert(index);
    }
    pages.sort_by_key(|page| page_order.get(&page.page_id).copied().unwrap_or(usize::MAX));
    let mut successful_hashes = BTreeMap::<String, String>::new();
    let mut duplicate_pages = Vec::new();
    for page in &pages {
        if let Some(hash) = &page.sha256 {
            if let Some(previous) = successful_hashes.insert(hash.clone(), page.page_id.clone()) {
                duplicate_pages.push(format!("{} duplicates {}", page.page_id, previous));
            }
        }
    }
    let mut seen_keys = BTreeSet::new();
    let mut failed_pages = Vec::new();
    for page in &pages {
        if page.error.is_some() {
            failed_pages.push(page.page_id.clone());
        } else {
            seen_keys.insert((page.chapter_id.clone(), page.ordinal));
        }
    }
    let expected_keys: BTreeSet<_> = request
        .pages
        .iter()
        .map(|page| (page.chapter_id.clone(), page.ordinal))
        .collect();
    let missing_ordinals = expected_keys
        .difference(&seen_keys)
        .map(|(_, ordinal)| *ordinal)
        .collect::<Vec<_>>();
    let expected_order = request
        .pages
        .iter()
        .map(|page| page.page_id.clone())
        .collect::<Vec<_>>();
    let actual_order = pages
        .iter()
        .filter(|page| page.error.is_none())
        .map(|page| page.page_id.clone())
        .collect::<Vec<_>>();
    let ordered = actual_order == expected_order;
    let downloaded_pages = pages.iter().filter(|page| page.error.is_none()).count();
    let complete = failed_pages.is_empty()
        && duplicate_pages.is_empty()
        && missing_ordinals.is_empty()
        && ordered;
    let manifest = DownloadManifest {
        contract_version: DOWNLOAD_MANIFEST_VERSION.into(),
        edition_id: request.edition_id,
        generated_at: now_string(),
        source_provenance: request.source_provenance,
        pages,
        completeness: CompletenessReceipt {
            expected_pages: request.pages.len(),
            downloaded_pages,
            failed_pages,
            duplicate_pages,
            missing_ordinals,
            ordered,
            complete,
        },
        cancelled: cancelled.load(std::sync::atomic::Ordering::Relaxed),
        output_dir: request.output_dir.to_string_lossy().into(),
    };
    let manifest_path = request.output_dir.join("manifest.json");
    fs::write(
        manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest serializable"),
    )?;
    fs::write(
        request.output_dir.join("completeness.json"),
        serde_json::to_vec_pretty(&manifest.completeness).expect("receipt serializable"),
    )?;
    Ok(manifest)
}

fn download_one(
    client: &PublicHttpClient,
    page: &DownloadPage,
    output_dir: &Path,
    resume: bool,
    cancelled: &std::sync::atomic::AtomicBool,
) -> PageReceipt {
    download_one_with_fetch(
        |locator| client.fetch(locator),
        client,
        page,
        output_dir,
        resume,
        cancelled,
    )
}

fn download_one_with_fetch<F>(
    fetch: F,
    client: &PublicHttpClient,
    page: &DownloadPage,
    output_dir: &Path,
    resume: bool,
    cancelled: &std::sync::atomic::AtomicBool,
) -> PageReceipt
where
    F: Fn(&str) -> Result<FetchResponse, DownloadError>,
{
    let stem = format!(
        "page-{:05}-{}",
        page.ordinal,
        sanitize_filename(&page.page_id)
    );
    let filename = |extension: &str| output_dir.join(format!("{stem}.{extension}"));
    let mut base = PageReceipt {
        page_id: page.page_id.clone(),
        chapter_id: page.chapter_id.clone(),
        ordinal: page.ordinal,
        locator: public_locator(&page.locator),
        relative_path: None,
        sha256: None,
        bytes: 0,
        attempts: 0,
        validation: None,
        error: None,
        provenance: page.provenance.clone(),
    };
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        base.error = Some("cancelled".into());
        return base;
    }
    // CDNs can negotiate a different format than the URL suffix suggests.
    if resume {
        for ext in ["jpg", "png", "webp", "gif"] {
            let target = filename(ext);
            let Ok(bytes) = fs::read(&target) else {
                continue;
            };
            let Ok(validation) = validate_image(200, None, &bytes, client.policy.max_body_bytes)
            else {
                continue;
            };
            if extension_for(Some(&validation.media_type)) != ext {
                continue;
            }
            base.relative_path = Some(format!("{stem}.{ext}"));
            base.sha256 = Some(sha256_hex(&bytes));
            base.bytes = validation.bytes;
            base.validation = Some(validation);
            return base;
        }
    }
    let mut download_candidate = |locator: &str| {
        fetch(locator).and_then(|response| {
            base.attempts = base.attempts.saturating_add(response.attempts);
            let validation = validate_image(
                response.status,
                response.media_type.as_deref().or_else(|| {
                    if locator.ends_with(".webp") {
                        Some("image/webp")
                    } else if locator.ends_with(".jpg") {
                        Some("image/jpeg")
                    } else {
                        page.media_type.as_deref()
                    }
                }),
                &response.body,
                client.policy.max_body_bytes,
            )?;
            let hash = sha256_hex(&response.body);
            let extension = extension_for(Some(&validation.media_type));
            let target = filename(extension);
            let tmp = target.with_extension(format!("{extension}.part"));
            fs::write(&tmp, &response.body)?;
            fs::rename(&tmp, &target)?;
            Ok((validation, hash, response.body.len() as u64, target))
        })
    };
    let primary_error = match download_candidate(&page.locator) {
        Ok((validation, hash, bytes, target)) => {
            base.relative_path = Some(
                target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            );
            base.sha256 = Some(hash);
            base.bytes = bytes;
            base.validation = Some(validation);
            return base;
        }
        Err(error) => error,
    };
    if is_remote_fetch_failure(&primary_error) {
        if let Some(fallback) = page
            .fallback_locator
            .as_deref()
            .filter(|fallback| safe_nhentai_thumbnail_pair(&page.locator, fallback))
        {
            match download_candidate(fallback) {
                Ok((validation, hash, bytes, target)) => {
                    base.relative_path = Some(
                        target
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into(),
                    );
                    base.sha256 = Some(hash);
                    base.bytes = bytes;
                    base.validation = Some(validation);
                    base.provenance.evidence.push(EvidenceRef {
                        kind: EvidenceKind::SourceResponse,
                        reference: format!(
                            "nhentai thumbnail fallback: {fallback} after {} failed",
                            public_locator(&page.locator)
                        ),
                        fields_supported: vec![
                            "fallback_locator".into(),
                            "primary_locator_failed".into(),
                        ],
                    });
                    return base;
                }
                Err(fallback_error) => {
                    base.error = Some(format!(
                        "primary download failed: {primary_error}; thumbnail fallback failed: {fallback_error}"
                    ));
                }
            }
        } else {
            base.error = Some(primary_error.to_string());
        }
    } else {
        base.error = Some(primary_error.to_string());
    }
    base
}

fn is_remote_fetch_failure(error: &DownloadError) -> bool {
    matches!(
        error,
        DownloadError::Request { .. }
            | DownloadError::HttpStatus { .. }
            | DownloadError::BodyTooLarge
            | DownloadError::InvalidImage(_)
    )
}

fn safe_nhentai_thumbnail_pair(primary: &str, fallback: &str) -> bool {
    let Ok(primary_url) = reqwest::Url::parse(primary) else {
        return false;
    };
    let Ok(fallback_url) = reqwest::Url::parse(fallback) else {
        return false;
    };
    if primary_url.scheme() != "https"
        || primary_url.host_str() != Some("i2.nhentai.net")
        || !primary_url.username().is_empty()
        || primary_url.password().is_some()
        || primary_url.port().is_some()
        || primary_url.query().is_some()
        || primary_url.fragment().is_some()
        || fallback_url.scheme() != "https"
        || fallback_url.host_str() != Some("t2.nhentai.net")
        || !fallback_url.username().is_empty()
        || fallback_url.password().is_some()
        || fallback_url.port().is_some()
        || fallback_url.query().is_some()
        || fallback_url.fragment().is_some()
    {
        return false;
    }
    let Some(fallback_capture) = Regex::new(r"^/galleries/(\d+)/(\d+)t\.(?:webp|jpg)$")
        .expect("constant nhentai thumbnail regex")
        .captures(fallback_url.path())
    else {
        return false;
    };
    let expected_primary = format!(
        "/galleries/{}/{}.jpg",
        fallback_capture.get(1).expect("gallery capture").as_str(),
        fallback_capture.get(2).expect("page capture").as_str()
    );
    primary_url.path() == expected_primary
}

pub(crate) fn public_locator(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or_default().to_owned()
}

fn extension_for(media_type: Option<&str>) -> &'static str {
    match media_type
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
    {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "jpg",
    }
}
fn sanitize_filename(value: &str) -> String {
    let value = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    if value.is_empty() {
        "asset".into()
    } else {
        value.chars().take(80).collect()
    }
}
fn now_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "0".into())
}

pub fn pages_from_edition(edition: &crate::model::Edition) -> Vec<DownloadPage> {
    edition
        .chapters
        .iter()
        .flat_map(|chapter| {
            chapter.pages.iter().flat_map(move |page| {
                page.assets.iter().map(move |asset| DownloadPage {
                    page_id: page.page_id.clone(),
                    chapter_id: chapter.chapter_id.clone(),
                    ordinal: page.ordinal,
                    locator: asset.locator.clone(),
                    fallback_locator: asset.fallback_locator.clone(),
                    source_url: page.entry_url.clone(),
                    media_type: asset.media_type.clone(),
                    provenance: asset.provenance.clone(),
                })
            })
        })
        .collect()
}

pub fn user_input_provenance(adapter_id: &str, source_url: &str) -> Provenance {
    Provenance {
        adapter_id: adapter_id.into(),
        source_url: source_url.into(),
        observed_at: None,
        evidence: vec![EvidenceRef {
            kind: EvidenceKind::UserInput,
            reference: "cli argument".into(),
            fields_supported: vec!["source_url".into()],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::time::{SystemTime, UNIX_EPOCH};

    const ONE_PIXEL_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0dIDAT\x08\xd7c\xf8\xcf\xc0\xf0\x1f\x00\x05\x00\x01\xff\x89\x99=\x1d\x00\x00\x00\x00IEND\xaeB\x60\x82";

    fn unique_test_suffix() -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos().to_string())
            .unwrap_or_else(|_| "0".into())
    }
    }

    fn image_server(expected_requests: usize) -> (String, std::thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut served = 0;
            for stream in listener.incoming().take(expected_requests) {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0; 1024];
                let _ = stream.read(&mut request);
                let mut body = ONE_PIXEL_PNG.to_vec();
                body.push(served as u8);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                served += 1;
            }
            served
        });
        (format!("http://{address}"), handle)
    }

    fn network_request(base_url: &str, max_requests: u32, page_count: usize) -> DownloadRequest {
        let pages = (1..=page_count)
            .map(|ordinal| DownloadPage {
                page_id: format!("page-{ordinal}"),
                chapter_id: "chapter".into(),
                ordinal: ordinal as u32,
                locator: format!("{base_url}/{ordinal}.png"),
                fallback_locator: None,
                source_url: base_url.into(),
                media_type: Some("image/png".into()),
                provenance: Provenance {
                    adapter_id: "test".into(),
                    source_url: base_url.into(),
                    observed_at: None,
                    evidence: vec![],
                },
            })
            .collect();
        let mut policy = FetchPolicy::offline();
        policy.network_allowed = true;
        policy.max_requests = max_requests;
        policy.min_delay_ms = 0;
        policy.allowed_hosts = vec!["127.0.0.1".into()];
        DownloadRequest {
            edition_id: "edition".into(),
            source_provenance: vec![],
            pages,
            output_dir: std::env::temp_dir()
<<<<<<< HEAD
                .join(format!("xxx-download-budget-{}", unique_test_suffix())),
=======
                .join(format!("xxx-download-budget-{}", test_temp_id())),
>>>>>>> 43c975a (preserve HanimeOne thumbnail fallback locators)
            policy,
            retries: 0,
            max_concurrency: 1,
            timeout: Duration::from_secs(5),
            resume: false,
            cancellation: None,
        }
    }

    fn test_client() -> PublicHttpClient {
        PublicHttpClient::new(FetchPolicy::offline(), 0, Duration::from_secs(1)).unwrap()
    }

    fn test_page(locator: &str, fallback_locator: Option<&str>) -> DownloadPage {
        DownloadPage {
            page_id: "chapter:1".into(),
            chapter_id: "chapter".into(),
            ordinal: 1,
            locator: locator.into(),
            fallback_locator: fallback_locator.map(str::to_string),
            source_url: "https://hanimeone.me/comic/134202/1".into(),
            media_type: Some("image/jpeg".into()),
            provenance: Provenance {
                adapter_id: "hanimeone".into(),
                source_url: "https://hanimeone.me/comic/134202/1".into(),
                observed_at: None,
                evidence: vec![],
            },
        }
    }

    fn response(body: &[u8]) -> FetchResponse {
        FetchResponse {
            status: 200,
            media_type: Some("image/png".into()),
            body: body.to_vec(),
            attempts: 1,
            final_url: "https://i2.nhentai.net/".into(),
        }
    }

    #[test]
    fn validates_signature_mime_and_dimensions() {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0dIDAT\x08\xd7c\xf8\xcf\xc0\xf0\x1f\x00\x05\x00\x01\xff\x89\x99=\x1d\x00\x00\x00\x00IEND\xaeB";
        let result = validate_image(200, Some("image/png"), png, 1000).unwrap();
        assert_eq!((result.width, result.height), (1, 1));
        assert!(validate_image(200, Some("text/html"), png, 1000).is_err());
    }
    #[test]
    fn retry_delay_is_bounded() {
        assert!(retry_delay(20) <= Duration::from_secs(2));
    }

    #[test]
    fn request_limit_records_failed_pages_after_budget_is_exhausted() {
        let (base_url, server) = image_server(1);
        let request = network_request(&base_url, 1, 2);
        let output = request.output_dir.clone();
        let manifest = download(request).unwrap();
        assert_eq!(manifest.completeness.downloaded_pages, 1);
        assert_eq!(manifest.completeness.failed_pages, vec!["page-2"]);
        assert!(!manifest.completeness.complete);
        assert_eq!(server.join().unwrap(), 1);
        let _ = fs::remove_dir_all(output);
    }

    #[test]
    fn request_budget_allows_complete_multi_page_download() {
        let (base_url, server) = image_server(3);
        let request = network_request(&base_url, 3, 3);
        let output = request.output_dir.clone();
        let manifest = download(request).unwrap();
        assert_eq!(manifest.completeness.downloaded_pages, 3);
        assert!(manifest.completeness.complete);
        assert_eq!(server.join().unwrap(), 3);
        let _ = fs::remove_dir_all(output);
    }

    #[test]
    fn records_duplicate_pages_and_supports_resume() {
        let root = std::env::temp_dir().join(format!("xxx-download-{}", unique_test_suffix()));
        let output = root.join("output");
        fs::create_dir_all(&root).unwrap();
        let image = root.join("image.png");
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0dIDAT\x08\xd7c\xf8\xcf\xc0\xf0\x1f\x00\x05\x00\x01\xff\x89\x99=\x1d\x00\x00\x00\x00IEND\xaeB";
        fs::write(&image, png).unwrap();
        let page = |id: &str, ordinal| DownloadPage {
            page_id: id.into(),
            chapter_id: "chapter".into(),
            ordinal,
            locator: format!("file://{}", image.display()),
            fallback_locator: None,
            source_url: "file://fixture".into(),
            media_type: Some("image/png".into()),
            provenance: Provenance {
                adapter_id: "fixture".into(),
                source_url: "file://fixture".into(),
                observed_at: None,
                evidence: vec![],
            },
        };
        let request =
            DownloadRequest::offline("edition", vec![page("p1", 1), page("p2", 2)], &output);
        let first = download(request.clone()).unwrap();
        assert!(!first.completeness.complete);
        assert_eq!(first.completeness.duplicate_pages.len(), 1);
        let second = download(request).unwrap();
        assert_eq!(
            second.pages.iter().map(|page| page.attempts).sum::<u32>(),
            0
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn records_missing_page_without_losing_manifest() {
        let output =
            std::env::temp_dir().join(format!("xxx-download-missing-{}", unique_test_suffix()));
        let page = DownloadPage {
            page_id: "missing".into(),
            chapter_id: "chapter".into(),
            ordinal: 1,
            locator: "file:///tmp/xxx-does-not-exist.png".into(),
            fallback_locator: None,
            source_url: "file://fixture".into(),
            media_type: Some("image/png".into()),
            provenance: Provenance {
                adapter_id: "fixture".into(),
                source_url: "file://fixture".into(),
                observed_at: None,
                evidence: vec![],
            },
        };
        let manifest = download(DownloadRequest::offline("edition", vec![page], &output)).unwrap();
        assert!(!manifest.completeness.complete);
        assert_eq!(manifest.completeness.failed_pages, vec!["missing"]);
        let _ = fs::remove_dir_all(output);
    }

    #[test]
    fn sorts_concurrent_manifest_pages_and_marks_complete() {
        let root =
            std::env::temp_dir().join(format!("xxx-download-ordered-{}", unique_test_suffix()));
        let output = root.join("output");
        fs::create_dir_all(&root).unwrap();
        let mut pages = Vec::new();
        for (page_id, chapter_id, image_width) in [
            ("1", "chapter-1", 1),
            ("2", "chapter-2", 2),
            ("10", "chapter-10", 10),
        ] {
            let image_path = root.join(format!("image-{page_id}.png"));
            let image = image::ImageBuffer::from_pixel(
                image_width,
                1,
                image::Rgb([image_width as u8, 0, 0]),
            );
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            fs::write(&image_path, bytes.into_inner()).unwrap();
            pages.push(DownloadPage {
                page_id: page_id.into(),
                chapter_id: chapter_id.into(),
                ordinal: 1,
                locator: format!("file://{}", image_path.display()),
                fallback_locator: None,
                source_url: "file://fixture".into(),
                media_type: Some("image/png".into()),
                provenance: Provenance {
                    adapter_id: "fixture".into(),
                    source_url: "file://fixture".into(),
                    observed_at: None,
                    evidence: vec![],
                },
            });
        }
        let mut request = DownloadRequest::offline("edition", pages, &output);
        request.max_concurrency = 8;

        let manifest = download(request).unwrap();

        assert_eq!(
            manifest
                .pages
                .iter()
                .map(|page| page.page_id.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2", "10"]
        );
        assert!(manifest.completeness.ordered);
        assert!(manifest.completeness.complete);
        assert!(manifest.completeness.failed_pages.is_empty());
        assert!(manifest.completeness.duplicate_pages.is_empty());
        assert!(manifest.completeness.missing_ordinals.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_bad_signature() {
        assert!(validate_image(200, Some("image/png"), b"not image", 100).is_err());
    }

    #[test]
    fn original_success_does_not_request_thumbnail_fallback() {
        let output = std::env::temp_dir().join(format!("xxx-download-primary-{}", test_temp_id()));
        fs::create_dir_all(&output).unwrap();
        let requested = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requested);
        let page = test_page(
            "https://i2.nhentai.net/galleries/134202/1.jpg",
            Some("https://t2.nhentai.net/galleries/134202/1t.webp"),
        );
        let receipt = download_one_with_fetch(
            move |locator| {
                seen.lock().unwrap().push(locator.to_string());
                Ok(response(ONE_PIXEL_PNG))
            },
            &test_client(),
            &page,
            &output,
            false,
            &AtomicBool::new(false),
        );
        assert_eq!(
            requested.lock().unwrap().as_slice(),
            &["https://i2.nhentai.net/galleries/134202/1.jpg"]
        );
        assert!(receipt.error.is_none());
        assert!(receipt.provenance.evidence.is_empty());
        let _ = fs::remove_dir_all(output);
    }

    #[test]
    fn failed_original_requests_strict_thumbnail_fallback_and_records_provenance() {
        let output = std::env::temp_dir().join(format!("xxx-download-fallback-{}", test_temp_id()));
        fs::create_dir_all(&output).unwrap();
        let requested = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requested);
        let page = test_page(
            "https://i2.nhentai.net/galleries/134202/1.jpg",
            Some("https://t2.nhentai.net/galleries/134202/1t.webp"),
        );
        let receipt = download_one_with_fetch(
            move |locator| {
                seen.lock().unwrap().push(locator.to_string());
                if locator.starts_with("https://i2.") {
                    Err(DownloadError::HttpStatus { status: 404 })
                } else {
                    Ok(response(ONE_PIXEL_PNG))
                }
            },
            &test_client(),
            &page,
            &output,
            false,
            &AtomicBool::new(false),
        );
        assert_eq!(
            requested.lock().unwrap().as_slice(),
            &[
                "https://i2.nhentai.net/galleries/134202/1.jpg",
                "https://t2.nhentai.net/galleries/134202/1t.webp"
            ]
        );
        assert!(receipt.error.is_none());
        assert!(receipt
            .provenance
            .evidence
            .iter()
            .any(|e| e.reference.contains("nhentai thumbnail fallback")
                && e.reference.contains("1t.webp")));
        let _ = fs::remove_dir_all(output);
    }

    #[test]
    fn non_matching_locator_cannot_trigger_thumbnail_fallback() {
        assert!(!safe_nhentai_thumbnail_pair(
            "https://i2.nhentai.net/galleries/134202/1.jpg",
            "https://t2.nhentai.net/galleries/134202/1t.png"
        ));
        assert!(!safe_nhentai_thumbnail_pair(
            "https://i2.nhentai.net/galleries/134202/1.jpg?size=full",
            "https://t2.nhentai.net/galleries/134202/1t.webp"
        ));
        assert!(!safe_nhentai_thumbnail_pair(
            "https://i2.nhentai.net/galleries/134202/1.jpg",
            "https://t2.nhentai.net/galleries/134202/2t.webp"
        ));
    }
}
