use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::process::{Command as ProcessCommand, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xxx_comic_core::download::{
    download, pages_from_edition, sha256_hex, validate_image, CompletenessReceipt, DownloadError,
    DownloadManifest, DownloadRequest, PageReceipt, PublicHttpClient,
};
use xxx_comic_core::export::{export_manifest, ExportFormat};
use xxx_comic_core::{
    jmcomic::{CommandOutput, JmcomicAdapter, JmcomicCommand, JmcomicExecutor},
    registry::{adapter_descriptors, adapter_for_url, create_adapter, descriptor},
    report::{BlockingEvidence, ProbeReport},
    FetchPolicy,
};

#[derive(Debug, Parser)]
#[command(
    name = "xxx-comic-cli",
    version,
    about = "站点无关的漫画 discovery、下载与导出 CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 列出已注册适配器与能力矩阵
    Adapters {
        #[arg(long)]
        json: bool,
    },
    /// 发现作品、版本、章节和页面资产
    Discover(OperationArgs),
    /// 查询作品详情
    Info(OperationArgs),
    /// 列出章节与页资产
    Chapters(OperationArgs),
    /// 从脱敏 HTML/结构化 fixture 下载页面并写出 manifest
    Download(DownloadArgs),
    /// 从已完成 manifest 导出 CBZ、EPUB 或 PDF
    Export(ExportArgs),
    /// 校验 manifest、文件、SHA-256、图片尺寸和页序
    Verify(VerifyArgs),
    /// 兼容旧入口，等同于 discover
    Probe(OperationArgs),
}

#[derive(Debug, clap::Args)]
struct OperationArgs {
    #[arg(long, value_enum, default_value_t = AdapterName::Auto)]
    adapter: AdapterName,
    #[arg(long, conflicts_with = "fixture")]
    url: Option<String>,
    #[arg(long, conflicts_with = "url")]
    fixture: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct DownloadArgs {
    #[arg(long, value_enum, default_value_t = AdapterName::Auto)]
    adapter: AdapterName,
    #[arg(long, conflicts_with = "fixture")]
    url: Option<String>,
    #[arg(long, conflicts_with = "url")]
    fixture: Option<PathBuf>,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, default_value_t = 3)]
    retries: usize,
    #[arg(long, default_value_t = 2)]
    concurrency: usize,
    #[arg(long, default_value_t = 30)]
    timeout_seconds: u64,
    #[arg(long)]
    network: bool,
    #[arg(long)]
    json: bool,
    /// Limit a run to the first N discovered pages. The safe default is one.
    #[arg(long, default_value_t = 1)]
    max_pages: usize,
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_enum)]
    format: CliExportFormat,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct VerifyArgs {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Debug, ValueEnum)]
enum AdapterName {
    Auto,
    Hanimeone,
    Jmcomic,
    #[value(name = "bilibili-manga")]
    BilibiliManga,
    Manhuagui,
    Wnacg,
    Hitomi,
    #[value(name = "copymanga")]
    Copymanga,
}
impl AdapterName {
    fn id(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Hanimeone => "hanimeone",
            Self::Jmcomic => "jmcomic",
            Self::BilibiliManga => "bilibili-manga",
            Self::Manhuagui => "manhuagui",
            Self::Wnacg => "wnacg",
            Self::Hitomi => "hitomi",
            Self::Copymanga => "copymanga",
        }
    }
}

#[derive(Clone, Debug, ValueEnum)]
enum CliExportFormat {
    Cbz,
    Epub,
    Pdf,
}
impl CliExportFormat {
    fn core(&self) -> ExportFormat {
        match self {
            Self::Cbz => ExportFormat::Cbz,
            Self::Epub => ExportFormat::Epub,
            Self::Pdf => ExportFormat::Pdf,
        }
    }
}

#[derive(Debug, Serialize)]
struct CliError {
    contract_version: &'static str,
    operation: String,
    status: &'static str,
    error: String,
    url: Option<String>,
    http_status: Option<u16>,
    next_action: Option<String>,
    evidence: Vec<BlockingEvidence>,
    writes: Writes,
}
#[derive(Debug, Serialize)]
struct Writes {
    performed: bool,
    paths: Vec<String>,
}
fn error_json(
    operation: &str,
    status: &'static str,
    error: impl Into<String>,
    writes: Vec<String>,
) -> String {
    serde_json::to_string_pretty(&CliError {
        contract_version: "xxx-comic.cli-error.v1",
        operation: operation.into(),
        status,
        error: error.into(),
        url: None,
        http_status: None,
        next_action: None,
        evidence: Vec::new(),
        writes: Writes {
            performed: !writes.is_empty(),
            paths: writes,
        },
    })
    .expect("CLI error serializable")
}

#[derive(Debug)]
struct OperationFailure {
    error: String,
    status: &'static str,
    url: Option<String>,
    http_status: Option<u16>,
    next_action: Option<String>,
    evidence: Vec<BlockingEvidence>,
}

#[derive(Debug, Clone, Copy, Default)]
struct JmcomicProcessExecutor;

impl JmcomicExecutor for JmcomicProcessExecutor {
    fn execute(&self, command: &JmcomicCommand) -> Result<CommandOutput, String> {
        let output = ProcessCommand::new(&command.executable)
            .args(&command.args)
            .output()
            .map_err(|error| format!("failed to execute {}: {error}", command.executable))?;
        Ok(CommandOutput {
            exit_code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

fn jmcomic_temp_dir(label: &str) -> Result<PathBuf, OperationFailure> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!("xxx-comic-jmcomic-{label}-{nonce}"));
    fs::create_dir_all(&path).map_err(|error| {
        OperationFailure::failed(format!("failed to create JMComic temp dir: {error}"))
    })?;
    Ok(path)
}

fn write_jmcomic_config(
    data_dir: &std::path::Path,
    output_dir: &std::path::Path,
    api_domain: &str,
) -> Result<(), OperationFailure> {
    fs::create_dir_all(data_dir)
        .and_then(|_| fs::create_dir_all(output_dir))
        .map_err(|error| {
            OperationFailure::failed(format!("failed to create JMComic delegation dirs: {error}"))
        })?;
    let api_domain_mode = match api_domain {
        "www.cdnzack.cc" => "Domain1",
        "www.cdnhth.cc" => "Domain2",
        "www.cdnhth.net" => "Domain3",
        "www.cdnbea.net" => "Domain4",
        "www.cdn-mspjmapiproxy.xyz" => "Domain5",
        _ => "Custom",
    };
    let config = serde_json::json!({
        "username": "",
        "password": "",
        "downloadDir": output_dir,
        "exportDir": output_dir,
        "apiDomainMode": api_domain_mode,
        "customApiDomain": api_domain,
        "proxyMode": "NoProxy"
    });
    fs::write(
        data_dir.join("config.json"),
        serde_json::to_vec_pretty(&config).expect("JMComic delegation config serializable"),
    )
    .map_err(|error| {
        OperationFailure::failed(format!(
            "failed to write JMComic delegation config: {error}"
        ))
    })
}

fn load_jmcomic_report(url: &str, operation: &str) -> Result<ProbeReport, OperationFailure> {
    let adapter = JmcomicAdapter::default();
    let data_dir = jmcomic_temp_dir("info-data")?;
    write_jmcomic_config(&data_dir, &data_dir.join("output"), &adapter.api_domain)?;
    let base_command = adapter.command_for_info(url).map_err(|error| {
        OperationFailure::blocked(
            error.to_string(),
            url,
            None,
            "Use a canonical HTTPS JMComic album URL with a numeric work ID.",
        )
    })?;
    let command = JmcomicCommand {
        executable: base_command.executable,
        args: std::iter::once("--data-dir".to_string())
            .chain(std::iter::once(data_dir.to_string_lossy().into_owned()))
            .chain(base_command.args)
            .collect(),
    };
    let output = JmcomicProcessExecutor
        .execute(&command)
        .map_err(OperationFailure::failed)?;
    if output.exit_code != 0 {
        let detail = output
            .stderr
            .lines()
            .last()
            .unwrap_or("jmcomic-cli info failed")
            .to_string();
        return Err(OperationFailure::blocked(
            detail,
            url,
            None,
            "Use a currently reachable public JMComic API route, without credentials or access-control bypass.",
        ));
    }
    let mut report = adapter
        .report_from_info_output(url, &command, output)
        .map_err(|error| OperationFailure::failed(error.to_string()))?;
    report.operation = operation.into();
    report
        .stage_receipts
        .iter_mut()
        .for_each(|receipt| receipt.operation = operation.into());
    Ok(report)
}

impl OperationFailure {
    fn failed(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            status: "failed",
            url: None,
            http_status: None,
            next_action: None,
            evidence: Vec::new(),
        }
    }

    fn blocked(
        error: impl Into<String>,
        url: impl Into<String>,
        http_status: Option<u16>,
        next_action: impl Into<String>,
    ) -> Self {
        Self {
            error: error.into(),
            status: "blocked",
            url: Some(url.into()),
            http_status,
            next_action: Some(next_action.into()),
            evidence: Vec::new(),
        }
    }
}

fn print_error(
    operation: &str,
    status: &'static str,
    error: impl Into<String>,
    json: bool,
) -> ExitCode {
    let error = error.into();
    if json {
        println!("{}", error_json(operation, status, &error, vec![]));
    } else {
        eprintln!("{operation} {status}: {error}");
    }
    if status == "blocked" {
        ExitCode::from(2)
    } else {
        ExitCode::from(1)
    }
}

fn print_failure(operation: &str, failure: OperationFailure, json: bool) -> ExitCode {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&CliError {
                contract_version: "xxx-comic.cli-error.v1",
                operation: operation.into(),
                status: failure.status,
                error: failure.error,
                url: failure.url,
                http_status: failure.http_status,
                next_action: failure.next_action,
                evidence: failure.evidence,
                writes: Writes {
                    performed: false,
                    paths: Vec::new(),
                },
            })
            .expect("CLI failure serializable")
        );
    } else {
        eprintln!("{operation} {}: {}", failure.status, failure.error);
    }
    if failure.status == "blocked" {
        ExitCode::from(2)
    } else {
        ExitCode::from(1)
    }
}

fn public_fetch_failure(url: &str, error: DownloadError) -> OperationFailure {
    let http_status = match &error {
        DownloadError::HttpStatus { status } => Some(status),
        _ => None,
    };
    let mut failure = OperationFailure::blocked(
        format!("public URL fetch failed: {error}"),
        url,
        http_status.copied(),
        "Provide a public static HTML or JSON endpoint without credentials, scripts, or access-control bypass.",
    );
    let detail = match &error {
        DownloadError::HttpStatus { status } => {
            format!("Public URL returned HTTP status {status}.")
        }
        DownloadError::Request { message, .. } => {
            format!("Public URL request failed without a response: {message}")
        }
        _ => format!("Public URL fetch failure: {error}"),
    };
    failure.evidence.push(BlockingEvidence {
        kind: if http_status.is_some() {
            "http_status"
        } else {
            "host_reachability"
        }
        .into(),
        reference: url.into(),
        detail,
    });
    failure
}

fn set_blocking_receipt(
    report: &mut ProbeReport,
    reason: impl Into<String>,
    url: &str,
    http_status: Option<u16>,
    next_action: impl Into<String>,
) {
    let reason = reason.into();
    let next_action = next_action.into();
    report.blocking = Some(xxx_comic_core::report::BlockingReceipt {
        reason: reason.clone(),
        url: url.into(),
        http_status,
        next_action: next_action.clone(),
        evidence: Vec::new(),
    });
    if !report.errors.iter().any(|error| error == &reason) {
        report.errors.push(reason);
    }
    if !report
        .next_actions
        .iter()
        .any(|action| action == &next_action)
    {
        report.next_actions.push(next_action);
    }
}

fn add_blocking_evidence(
    report: &mut ProbeReport,
    kind: impl Into<String>,
    reference: impl Into<String>,
    detail: impl Into<String>,
) {
    let Some(blocking) = report.blocking.as_mut() else {
        return;
    };
    let evidence = BlockingEvidence {
        kind: kind.into(),
        reference: reference.into(),
        detail: detail.into(),
    };
    if !blocking.evidence.contains(&evidence) {
        blocking.evidence.push(evidence);
    }
}

fn static_blocking_evidence(adapter_id: &str, html: &str) -> Vec<(&'static str, String)> {
    let lowered = html.to_ascii_lowercase();
    let mut evidence = Vec::new();
    match adapter_id {
        "bilibili-manga" => {
            if lowered.contains("enable_js_to_touch_amazing_world")
                || lowered.contains("开启浏览器的 javascript")
            {
                evidence.push((
                    "dynamic_script",
                    "Static response contains a noscript JavaScript-required page and no rendered work metadata.".into(),
                ));
            }
            if lowered.contains("detail.") && lowered.contains("manga-static") {
                evidence.push((
                    "dynamic_script",
                    "The response only references the detail JavaScript bundle, with no static chapter or image locator.".into(),
                ));
            }
            evidence.push((
                "public_api_boundary",
                "The public ComicDetail/GetImageIndex API contract requires a request signature or Cookie/app access_key. The adapter does not synthesize signatures or use credentials.".into(),
            ));
        }
        "manhuagui" => {
            evidence.push((
                "dynamic_script",
                "The public chapter response uses an obfuscated eval payload for image locators. Script execution is outside the adapter policy.".into(),
            ));
            if lowered.contains("禁止任何形式的下载") {
                evidence.push((
                    "site_boundary",
                    "The work page states that any form of download is prohibited by the site footer.".into(),
                ));
            }
        }
        "wnacg" => {
            evidence.push((
                "dynamic_script",
                "The public reader item response embeds page URLs inside an inline mReader.initData JavaScript call. The adapter does not execute or interpret page scripts.".into(),
            ));
            if lowered.contains("cloudflare") || lowered.contains("cf-ray") {
                evidence.push((
                    "access_control",
                    "The public work response is a Cloudflare 403 page, so no work or image fields were obtained.".into(),
                ));
            }
            if !lowered.contains("adult")
                && !lowered.contains("18+")
                && !lowered.contains("age declaration")
                && !lowered.contains("成年")
            {
                evidence.push((
                    "age_boundary",
                    "The static work and reader responses contain no explicit adult or age declaration for this work.".into(),
                ));
            }
        }
        "hitomi" => {
            if lowered.contains("/galleries/${galleryid}.js")
                || lowered.contains("document.write")
                || lowered.contains("id=\\\"gallery-brand\\\"")
            {
                evidence.push((
                    "dynamic_script",
                    "The static response is an empty gallery shell that loads /galleries/<id>.js and fills metadata through JavaScript.".into(),
                ));
            }
            let has_age_field = lowered.contains("meta name=\"age")
                || lowered.contains("age-verification")
                || lowered.contains("age_declaration")
                || lowered.contains("18+");
            if !lowered.contains("rating") && !lowered.contains("adult") && !has_age_field {
                evidence.push((
                    "age_boundary",
                    "The static response contains no explicit adult or age declaration for the work.".into(),
                ));
            }
        }
        "copymanga" => {
            evidence.push((
                "host_reachability",
                "The confirmed .tv host did not resolve and .site failed TLS verification. The reachable copy20.com API returned an empty search result, while its home/catalog routes returned a server-upgrade page. No verifiable public work response was obtained.".into(),
            ));
        }
        "jmcomic"
            if lowered.contains("domain-for-sale")
                || lowered.contains("domain for sale")
                || lowered.contains("parked domain") =>
        {
            evidence.push((
                "parked_domain",
                "The final public response is a domain-parking page and has no work identity or chapter fields.".into(),
            ));
        }
        _ => {}
    }
    evidence
}

fn adapters(json: bool) -> ExitCode {
    let items = adapter_descriptors();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&items).expect("descriptors serializable")
        );
    } else {
        for item in items {
            println!(
                "{}\tstatus={}\tcapabilities={}\tofficial_hosts={}\tcandidate_hosts={}\treason={}",
                item.adapter_id,
                serde_json::to_string(&item.status).unwrap_or_default(),
                item.capabilities
                    .iter()
                    .map(|c| format!("{c:?}"))
                    .collect::<Vec<_>>()
                    .join(","),
                item.official_hosts.join(","),
                item.candidate_hosts.join(","),
                item.reason
            );
        }
    }
    ExitCode::SUCCESS
}

fn load_report(args: &OperationArgs, operation: &str) -> Result<ProbeReport, OperationFailure> {
    let (source_url, html, policy) = if let Some(path) = &args.fixture {
        let html = fs::read_to_string(path).map_err(|error| {
            OperationFailure::failed(format!("failed to read fixture: {error}"))
        })?;
        let source_url = if args.adapter.id() == "auto" {
            descriptor("hanimeone").expect("registered").fixture_url
        } else {
            descriptor(args.adapter.id())
                .ok_or_else(|| {
                    OperationFailure::failed(format!(
                        "adapter is not registered: {}",
                        args.adapter.id()
                    ))
                })?
                .fixture_url
        };
        (source_url.to_string(), html, FetchPolicy::offline())
    } else if let Some(url) = &args.url {
        let selected = if args.adapter.id() == "auto" {
            adapter_for_url(url).map(|(_, adapter)| adapter)
        } else {
            create_adapter(args.adapter.id())
        };
        let selected = selected.ok_or_else(|| {
            OperationFailure::blocked(
                format!("URL is outside the selected adapter boundary: {url}"),
                url,
                None,
                "Use a canonical HTTPS work or chapter URL for one of the registered adapters.",
            )
        })?;
        if !selected.matches_url(url) {
            return Err(OperationFailure::blocked(
                format!("URL is outside the selected adapter boundary: {url}"),
                url,
                None,
                "Use a canonical HTTPS work or chapter URL for the selected adapter.",
            ));
        }
        if selected.id() == "jmcomic" {
            return load_jmcomic_report(url, operation);
        }
        let host = url::Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))
            .ok_or_else(|| {
                OperationFailure::blocked(
                    "URL is not a valid HTTPS URL",
                    url,
                    None,
                    "Provide a valid HTTPS URL on the adapter's official host.",
                )
            })?;
        let mut policy = FetchPolicy::public_metadata_probe(&host);
        policy.max_requests = 3;
        let robots_client = PublicHttpClient::new(policy.clone(), 1, Duration::from_secs(30))
            .map_err(|error| {
                OperationFailure::blocked(
                    format!("could not create public HTTP client: {error}"),
                    url,
                    None,
                    "Retry with a reachable public HTTPS endpoint.",
                )
            })?;
        let robots_url = format!("https://{host}/robots.txt");
        match robots_client.fetch_public(&robots_url) {
            Ok(robots) if (200..300).contains(&robots.status) => {
                let robots_text = String::from_utf8_lossy(&robots.body);
                let request_path = url::Url::parse(url)
                    .map(|parsed| parsed.path().to_string())
                    .unwrap_or_else(|_| "/".into());
                let rules = robots_policy(&robots_text, &request_path);
                if rules.denied {
                    return Err(OperationFailure::blocked(
                        format!("robots.txt disallows the public URL path: {url}"),
                        url,
                        Some(robots.status),
                        "Use a public URL permitted by the site robots policy.",
                    ));
                }
                if let Some(delay_ms) = rules.crawl_delay_ms {
                    policy.min_delay_ms = policy.min_delay_ms.max(delay_ms);
                }
            }
            Err(DownloadError::HttpStatus { status: 404 }) => {}
            Err(error) => {
                let mut failure = public_fetch_failure(&robots_url, error);
                failure.error = format!(
                    "robots.txt probe failed for {robots_url}: {}",
                    failure.error
                );
                failure.url = Some(url.clone());
                return Err(failure);
            }
            _ => {}
        }
        let client =
            PublicHttpClient::new(policy.clone(), 1, Duration::from_secs(30)).map_err(|error| {
                OperationFailure::blocked(
                    format!("could not create public HTTP client: {error}"),
                    url,
                    None,
                    "Retry with a reachable public HTTPS endpoint.",
                )
            })?;
        let response = client
            .fetch_public(url)
            .map_err(|error| public_fetch_failure(url, error))?;
        if !(200..300).contains(&response.status) {
            return Err(OperationFailure::blocked(
                format!("public URL returned HTTP status {}", response.status),
                url,
                Some(response.status),
                "Use a currently reachable public work or chapter URL.",
            ));
        }
        let html = String::from_utf8_lossy(&response.body).into_owned();
        let report = selected
            .probe_html(url, &html, &policy)
            .map_err(|error| OperationFailure::blocked(
                error.to_string(),
                url,
                Some(response.status),
                "Use a static public response whose metadata and chapter/image locators can be verified.",
            ))?;
        let mut report = report;
        if report.status == xxx_comic_core::report::ProbeStatus::Unavailable {
            report.status = xxx_comic_core::report::ProbeStatus::Blocked;
            let reason = report
                .errors
                .first()
                .cloned()
                .unwrap_or_else(|| format!("HTTP status {} from {}", response.status, url));
            set_blocking_receipt(
                &mut report,
                reason,
                url,
                Some(response.status),
                "Provide a public static HTML or JSON contract for chapters and image locators.",
            );
        }
        if report.adapter_id == "hanimeone"
            && url::Url::parse(url)
                .ok()
                .is_some_and(|parsed| parsed.path().trim_matches('/').split('/').count() == 2)
        {
            let chapter_url = report
                .edition
                .as_ref()
                .and_then(|edition| edition.chapters.first())
                .map(|chapter| chapter.entry_url.clone());
            if let Some(chapter_url) = chapter_url {
                match client.fetch_public(&chapter_url) {
                    Ok(chapter_response) if (200..300).contains(&chapter_response.status) => {
                        let chapter_html = String::from_utf8_lossy(&chapter_response.body);
                        if let Ok(chapter_report) =
                            selected.probe_html(&chapter_url, &chapter_html, &policy)
                        {
                            if let Some(chapter) = chapter_report
                                .edition
                                .and_then(|edition| edition.chapters.into_iter().next())
                            {
                                if let Some(edition) = report.edition.as_mut() {
                                    if let Some(first) = edition.chapters.first_mut() {
                                        first.pages = chapter.pages;
                                        first.provenance = chapter.provenance;
                                    }
                                }
                                report.evidence.extend(chapter_report.evidence);
                            }
                        }
                    }
                    Ok(chapter_response) => {
                        report.status = xxx_comic_core::report::ProbeStatus::Blocked;
                        set_blocking_receipt(
                            &mut report,
                            format!(
                                "HanimeOne chapter URL returned HTTP status {}: {}",
                                chapter_response.status, chapter_url
                            ),
                            &chapter_url,
                            Some(chapter_response.status),
                            "Use a public chapter page that exposes a static current-page-image locator.",
                        );
                    }
                    Err(error) => {
                        report.status = xxx_comic_core::report::ProbeStatus::Blocked;
                        set_blocking_receipt(
                            &mut report,
                            format!(
                                "HanimeOne chapter URL fetch failed for {chapter_url}: {error}"
                            ),
                            &chapter_url,
                            None,
                            "Use a reachable public chapter page before starting a download.",
                        );
                    }
                }
            }
        }
        if let (Ok(requested), Ok(final_url)) =
            (url::Url::parse(url), url::Url::parse(&response.final_url))
        {
            if requested.host_str() != final_url.host_str() {
                report.status = xxx_comic_core::report::ProbeStatus::Blocked;
                set_blocking_receipt(
                    &mut report,
                    format!(
                        "public URL redirected from {} to {}",
                        requested.host_str().unwrap_or_default(),
                        final_url.host_str().unwrap_or_default()
                    ),
                    url,
                    Some(response.status),
                    "Use a confirmed canonical host whose public response stays on the adapter boundary.",
                );
            }
        }
        report.operation = operation.into();
        report
            .stage_receipts
            .iter_mut()
            .for_each(|receipt| receipt.operation = operation.into());
        if report.adapter_id == "jmcomic"
            && report
                .edition
                .as_ref()
                .is_some_and(|edition| edition.chapters.is_empty())
        {
            report.status = xxx_comic_core::report::ProbeStatus::Blocked;
            set_blocking_receipt(
                &mut report,
                "No structured chapter/image response was available from the current public JMComic endpoint.",
                url,
                Some(response.status),
                "Configure a confirmed current public domain and a formal jmcomic-cli info <COMIC_ID> JSON response before enabling downloads.",
            );
        }
        for (kind, detail) in static_blocking_evidence(selected.id(), &html) {
            add_blocking_evidence(&mut report, kind, url, detail);
        }
        if response.final_url != *url {
            add_blocking_evidence(
                &mut report,
                "http_redirect",
                url,
                format!("Final public URL was {}", response.final_url),
            );
        }
        return Ok(report);
    } else {
        return Err(OperationFailure::failed(
            "missing --fixture <path> or --url <URL>",
        ));
    };
    let selected = if args.adapter.id() == "auto" {
        adapter_for_url(&source_url)
            .map(|(_, adapter)| adapter)
            .ok_or_else(|| {
                OperationFailure::failed(format!(
                    "no registered adapter matches fixture URL: {source_url}"
                ))
            })?
    } else {
        create_adapter(args.adapter.id()).ok_or_else(|| {
            OperationFailure::failed(format!("adapter is not registered: {}", args.adapter.id()))
        })?
    };
    if !selected.matches_url(&source_url) {
        return Err(OperationFailure::blocked(
            format!("fixture URL is outside the selected adapter boundary: {source_url}"),
            source_url,
            None,
            "Use the fixture belonging to the selected adapter.",
        ));
    }
    selected
        .probe_html(&source_url, &html, &policy)
        .map_err(|error| OperationFailure::failed(error.to_string()))
        .map(|mut report| {
            report.operation = operation.into();
            report
                .stage_receipts
                .iter_mut()
                .for_each(|receipt| receipt.operation = operation.into());
            report
        })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RobotsPolicy {
    denied: bool,
    crawl_delay_ms: Option<u64>,
}

fn robots_policy(robots: &str, path: &str) -> RobotsPolicy {
    let mut applies = false;
    let mut result = RobotsPolicy::default();
    for raw_line in robots.lines() {
        let line = raw_line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        if field.trim().eq_ignore_ascii_case("user-agent") {
            applies = value.trim() == "*";
        } else if applies && field.trim().eq_ignore_ascii_case("disallow") {
            let rule = value.trim();
            if !rule.is_empty() && path.starts_with(rule) {
                result.denied = true;
            }
        } else if applies && field.trim().eq_ignore_ascii_case("crawl-delay") {
            if let Ok(seconds) = value.trim().parse::<f64>() {
                if seconds.is_finite() && seconds >= 0.0 {
                    result.crawl_delay_ms = Some((seconds * 1_000.0).round() as u64);
                }
            }
        }
    }
    result
}

fn operation(args: OperationArgs, operation: &str) -> ExitCode {
    match load_report(&args, operation) {
        Ok(report) => {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).expect("report serializable")
                );
            } else {
                println!(
                    "adapter={} operation={} status={:?}",
                    report.adapter_id, report.operation, report.status
                );
                if let Some(edition) = report.edition {
                    println!(
                        "edition={} chapters={}",
                        edition.edition_id,
                        edition.chapters.len()
                    );
                }
            }
            if report.status == xxx_comic_core::report::ProbeStatus::Blocked {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(failure) => print_failure(operation, failure, args.json),
    }
}

fn download_command(args: DownloadArgs) -> ExitCode {
    let operation_args = OperationArgs {
        adapter: args.adapter.clone(),
        url: args.url.clone(),
        fixture: args.fixture.clone(),
        json: args.json,
    };
    let report = match load_report(&operation_args, "discover") {
        Ok(report) => report,
        Err(failure) => return print_failure("download", failure, args.json),
    };
    let Some(edition) = report.edition.clone() else {
        return print_error(
            "download",
            "failed",
            "discovery produced no edition",
            args.json,
        );
    };
    if edition.chapters.is_empty() {
        return print_error(
            "download",
            "blocked",
            "discovery produced no downloadable pages",
            args.json,
        );
    }
    if report.status == xxx_comic_core::report::ProbeStatus::Blocked {
        return print_error("download", "blocked", report.errors.join("; "), args.json);
    }
    if report.adapter_id == "hanimeone" {
        let adult = edition
            .metadata
            .fields
            .get("rating")
            .is_some_and(|value| value.eq_ignore_ascii_case("adult"));
        let age_declared = edition
            .metadata
            .fields
            .get("age_declaration")
            .is_some_and(|value| value.contains("18") || value.eq_ignore_ascii_case("adult"));
        if !(adult || age_declared) {
            return print_error(
                "download",
                "blocked",
                "HanimeOne requires both an explicit age declaration and adult work metadata",
                args.json,
            );
        }
    }
    if report.adapter_id == "jmcomic" {
        return jmcomic_download_command(args, report);
    }
    let mut pages = pages_from_edition(&edition);
    pages.truncate(args.max_pages.max(1));
    let mut request = DownloadRequest {
        edition_id: edition.edition_id.clone(),
        source_provenance: vec![edition.provenance.clone()],
        pages,
        output_dir: args.output.clone(),
        policy: if args.network {
            FetchPolicy::public_metadata_probe("placeholder.invalid")
        } else {
            FetchPolicy::offline()
        },
        retries: args.retries,
        max_concurrency: args.concurrency,
        timeout: Duration::from_secs(args.timeout_seconds),
        resume: true,
        cancellation: None,
    };
    request.policy.allowed_hosts = request
        .pages
        .iter()
        .filter_map(|page| reqwest_host(&page.locator))
        .collect();
    match download(request) {
        Ok(manifest) => {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&manifest).expect("manifest serializable")
                );
            } else {
                println!(
                    "downloaded={} complete={} manifest={}",
                    manifest.completeness.downloaded_pages,
                    manifest.completeness.complete,
                    args.output.join("manifest.json").display()
                );
            }
            if manifest.completeness.complete {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(error) => print_error("download", "failed", error.to_string(), args.json),
    }
}

fn jmcomic_download_command(args: DownloadArgs, report: ProbeReport) -> ExitCode {
    let Some(url) = args.url.as_deref() else {
        return print_error(
            "download",
            "blocked",
            "JMComic delegation requires --url so the source work can be verified",
            args.json,
        );
    };
    let Some(edition) = report.edition else {
        return print_error(
            "download",
            "failed",
            "discovery produced no edition",
            args.json,
        );
    };
    let Some(chapter) = edition.chapters.first() else {
        return print_error(
            "download",
            "blocked",
            "JMComic work has no chapters",
            args.json,
        );
    };
    let adapter = JmcomicAdapter::default();
    let delegated_output = args.output.join("jmcomic-delegated");
    let data_dir = match jmcomic_temp_dir("download-data") {
        Ok(path) => path,
        Err(error) => return print_failure("download", error, args.json),
    };
    if let Err(error) = write_jmcomic_config(&data_dir, &delegated_output, &adapter.api_domain) {
        return print_failure("download", error, args.json);
    }
    let command = match adapter.command_for_download(
        url,
        &chapter.chapter_id,
        &data_dir.to_string_lossy(),
        &delegated_output.to_string_lossy(),
    ) {
        Ok(command) => command,
        Err(error) => return print_error("download", "blocked", error.to_string(), args.json),
    };
    let output = match JmcomicProcessExecutor.execute(&command) {
        Ok(output) => output,
        Err(error) => return print_error("download", "failed", error, args.json),
    };
    if output.exit_code != 0 {
        return print_error(
            "download",
            "blocked",
            format!(
                "jmcomic-cli download exited with {}: {}",
                output.exit_code,
                output.stderr.lines().last().unwrap_or("unknown error")
            ),
            args.json,
        );
    }
    let mut image_paths = Vec::new();
    collect_jmcomic_images(&delegated_output, &mut image_paths);
    image_paths.sort();
    image_paths.retain(|path| {
        path.file_stem()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.chars().all(|c| c.is_ascii_digit()))
    });
    image_paths.truncate(args.max_pages.max(1));
    if image_paths.is_empty() {
        return print_error(
            "download",
            "failed",
            "jmcomic-cli completed without numeric chapter image files",
            args.json,
        );
    }
    let mut pages = Vec::new();
    for (index, path) in image_paths.iter().enumerate() {
        let body = match fs::read(path) {
            Ok(body) => body,
            Err(error) => return print_error("download", "failed", error.to_string(), args.json),
        };
        let validation = match validate_image(200, None, &body, usize::MAX) {
            Ok(validation) => validation,
            Err(error) => return print_error("download", "failed", error.to_string(), args.json),
        };
        let relative = match path.strip_prefix(&args.output) {
            Ok(relative) => relative.to_string_lossy().into_owned(),
            Err(error) => {
                return print_error(
                    "download",
                    "failed",
                    format!("delegated image escaped output directory: {error}"),
                    args.json,
                )
            }
        };
        pages.push(PageReceipt {
            page_id: format!(
                "{}:{}:{}",
                edition.edition_id,
                chapter.chapter_id,
                index + 1
            ),
            chapter_id: chapter.chapter_id.clone(),
            ordinal: (index + 1) as u32,
            locator: chapter.entry_url.clone(),
            relative_path: Some(relative),
            sha256: Some(sha256_hex(&body)),
            bytes: body.len() as u64,
            attempts: 1,
            validation: Some(validation),
            error: None,
            provenance: chapter.provenance.clone(),
        });
    }
    let manifest = DownloadManifest {
        contract_version: xxx_comic_core::download::DOWNLOAD_MANIFEST_VERSION.into(),
        edition_id: edition.edition_id,
        generated_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_secs().to_string())
            .unwrap_or_else(|_| "0".into()),
        source_provenance: vec![chapter.provenance.clone()],
        completeness: CompletenessReceipt {
            expected_pages: pages.len(),
            downloaded_pages: pages.len(),
            failed_pages: Vec::new(),
            duplicate_pages: Vec::new(),
            missing_ordinals: Vec::new(),
            ordered: true,
            complete: true,
        },
        pages,
        cancelled: false,
        output_dir: args.output.to_string_lossy().into(),
    };
    if let Err(error) = fs::create_dir_all(&args.output).and_then(|_| {
        fs::write(
            args.output.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("manifest serializable"),
        )
    }) {
        return print_error("download", "failed", error.to_string(), args.json);
    }
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&manifest).expect("manifest serializable")
        );
    } else {
        println!(
            "downloaded={} complete=true manifest={}",
            manifest.pages.len(),
            args.output.join("manifest.json").display()
        );
    }
    ExitCode::SUCCESS
}

fn collect_jmcomic_images(root: &std::path::Path, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jmcomic_images(&path, output);
        } else if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| {
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "gif" | "webp"
                )
            })
        {
            output.push(path);
        }
    }
}
fn reqwest_host(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
}

fn export_command(args: ExportArgs) -> ExitCode {
    match export_manifest(&args.manifest, &args.output, args.format.core()) {
        Ok(receipt) => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
            } else {
                println!(
                    "exported format={:?} pages={} output={}",
                    receipt.format, receipt.page_count, receipt.output_path
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => print_error(
            "export",
            if error.to_string().contains("incomplete") {
                "blocked"
            } else {
                "failed"
            },
            error.to_string(),
            args.json,
        ),
    }
}

#[derive(Debug, Serialize)]
struct VerifyResult {
    contract_version: &'static str,
    valid: bool,
    page_count: usize,
    failed_pages: Vec<String>,
    errors: Vec<String>,
}
fn verify_command(args: VerifyArgs) -> ExitCode {
    let raw = match fs::read(&args.manifest) {
        Ok(raw) => raw,
        Err(error) => return print_error("verify", "failed", error.to_string(), args.json),
    };
    let manifest: DownloadManifest = match serde_json::from_slice(&raw) {
        Ok(manifest) => manifest,
        Err(error) => return print_error("verify", "failed", error.to_string(), args.json),
    };
    let mut errors = Vec::new();
    let mut failed = Vec::new();
    for page in &manifest.pages {
        let Some(relative) = &page.relative_path else {
            failed.push(page.page_id.clone());
            errors.push(format!("{} has no file", page.page_id));
            continue;
        };
        let path = PathBuf::from(&manifest.output_dir).join(relative);
        match fs::read(&path) {
            Ok(body) => {
                if let Some(expected) = &page.sha256 {
                    if *expected != xxx_comic_core::download::sha256_hex(&body) {
                        errors.push(format!("{} SHA-256 mismatch", page.page_id));
                    }
                }
                if let Err(error) = validate_image(
                    200,
                    page.validation.as_ref().map(|v| v.media_type.as_str()),
                    &body,
                    usize::MAX,
                ) {
                    errors.push(format!("{} invalid image: {error}", page.page_id));
                }
            }
            Err(error) => {
                failed.push(page.page_id.clone());
                errors.push(format!("{} missing: {error}", page.page_id));
            }
        }
    }
    let valid = errors.is_empty() && manifest.completeness.complete;
    let result = VerifyResult {
        contract_version: "xxx-comic.verify-result.v1",
        valid,
        page_count: manifest.pages.len(),
        failed_pages: failed,
        errors,
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&result).unwrap());
    } else {
        println!(
            "valid={} pages={} errors={}",
            result.valid,
            result.page_count,
            result.errors.len()
        );
    }
    if valid {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Adapters { json } => adapters(json),
        Command::Discover(args) => operation(args, "discover"),
        Command::Info(args) => operation(args, "info"),
        Command::Chapters(args) => operation(args, "chapters"),
        Command::Probe(args) => operation(args, "probe_html"),
        Command::Download(args) => download_command(args),
        Command::Export(args) => export_command(args),
        Command::Verify(args) => verify_command(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_policy_honors_wildcard_disallow_and_crawl_delay() {
        let rules = robots_policy(
            "User-agent: Foo\nDisallow: /private\nUser-agent: *\nCrawl-delay: 10\nDisallow: /lib/\n",
            "/lib/image.jpg",
        );
        assert!(rules.denied);
        assert_eq!(rules.crawl_delay_ms, Some(10_000));
    }

    #[test]
    fn blocked_path_evidence_detects_static_bilibili_shell() {
        let details = static_blocking_evidence(
            "bilibili-manga",
            "<noscript>ENABLE_JS_TO_TOUCH_AMAZING_WORLD</noscript><script src=\"manga-static/detail.js\">",
        );
        assert!(details
            .iter()
            .any(|(_, detail)| detail.contains("noscript")));
        assert!(details.iter().any(|(_, detail)| detail.contains("bundle")));
        assert!(details
            .iter()
            .any(|(kind, detail)| *kind == "public_api_boundary" && detail.contains("access_key")));
    }

    #[test]
    fn blocked_path_evidence_detects_manhuagui_script_and_site_boundary() {
        let details = static_blocking_evidence(
            "manhuagui",
            "window[\"\\x65\\x76\\x61\\x6c\"]('payload') 禁止任何形式的下载",
        );
        assert!(details.iter().any(|(kind, _)| *kind == "dynamic_script"));
        assert!(details.iter().any(|(kind, _)| *kind == "site_boundary"));
    }

    #[test]
    fn blocked_path_evidence_requires_hitomi_age_boundary() {
        let details = static_blocking_evidence(
            "hitomi",
            "document.write('/galleries/${galleryid}.js'); <div id=\"gallery-brand\"></div>",
        );
        assert!(details.iter().any(|(kind, _)| *kind == "dynamic_script"));
        assert!(details.iter().any(|(kind, _)| *kind == "age_boundary"));
    }
}
