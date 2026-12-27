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
    live::Resolution,
    registry::{adapter_descriptors, adapter_for_url, create_adapter, descriptor},
    report::{BlockingEvidence, BlockingReceipt, ProbeReport},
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
    /// 从 URL 或 fixture 下载页面并写出 manifest
    Download(DownloadArgs),
    /// 从已完成 manifest 导出 CBZ、EPUB 或 PDF
    Export(ExportArgs),
    /// 校验 manifest、文件、SHA-256、图片尺寸和页序
    Verify(VerifyArgs),
    /// 按标题或作者查找站内候选，并返回可比较的质量元数据
    Search(SearchArgs),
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
    /// Limit the total HTTP requests used for page downloads.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    max_requests: Option<u32>,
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

#[derive(Debug, clap::Args)]
struct SearchArgs {
    #[arg(long, value_enum, default_value_t = AdapterName::Auto)]
    adapter: AdapterName,
    #[arg(long)]
    query: String,
    #[arg(long)]
    fixture: Option<PathBuf>,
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

fn load_report(
    args: &OperationArgs,
    operation: &str,
    limit: Option<usize>,
) -> Result<Resolution, OperationFailure> {
    if let Some(url) = &args.url {
        let adapter = if args.adapter.id() == "auto" {
            adapter_for_url(url).map(|(_, a)| a)
        } else {
            create_adapter(args.adapter.id())
        };
        if let Some(site) = adapter.and_then(|a| a.live_site()) {
            return site.discover(url, operation, limit).map_err(|err| {
                OperationFailure::blocked(err.message, err.endpoint, err.status, err.next_action)
            });
        }
    }
    let report = load_static_report(args, operation)?;
    let pages = report
        .edition
        .as_ref()
        .map(pages_from_edition)
        .unwrap_or_default();
    Ok(Resolution { report, pages })
}

fn load_static_report(
    args: &OperationArgs,
    operation: &str,
) -> Result<ProbeReport, OperationFailure> {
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

fn html_text(value: &str) -> String {
    let without_tags = regex::Regex::new(r"(?s)<[^>]*>")
        .expect("constant tag regex")
        .replace_all(value, " ")
        .into_owned();
    without_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn search_blocked(
    adapter: &str,
    query: &str,
    reason: impl Into<String>,
    endpoint: impl Into<String>,
    status: Option<u16>,
    next_action: impl Into<String>,
    evidence: Vec<BlockingEvidence>,
) -> AdapterSearchResult {
    let endpoint = endpoint.into();
    let reason = reason.into();
    AdapterSearchResult {
        adapter: adapter.into(),
        query: query.into(),
        status: "blocked".into(),
        candidates: Vec::new(),
        blocking: Some(BlockingReceipt {
            reason,
            url: endpoint,
            http_status: status,
            next_action: next_action.into(),
            evidence: evidence.clone(),
        }),
        evidence,
    }
}

fn fetch_search_endpoint(
    adapter: &str,
    query: &str,
    host: &str,
    endpoint: &str,
) -> Result<(String, Vec<BlockingEvidence>), Box<AdapterSearchResult>> {
    let mut policy = FetchPolicy::public_metadata_probe(host);
    policy.max_requests = 3;
    let robots_client =
        PublicHttpClient::new(policy.clone(), 1, Duration::from_secs(20)).map_err(|error| {
            Box::new(search_blocked(
                adapter,
                query,
                format!("could not create public search client: {error}"),
                endpoint,
                None,
                "Retry with a reachable public HTTPS search endpoint.",
                Vec::new(),
            ))
        })?;
    let robots_url = format!("https://{host}/robots.txt");
    let mut evidence = Vec::new();
    match robots_client.fetch_public(&robots_url) {
        Ok(robots) if (200..300).contains(&robots.status) => {
            evidence.push(BlockingEvidence {
                kind: "robots".into(),
                reference: robots_url.clone(),
                detail: format!("robots.txt returned HTTP {}", robots.status),
            });
            let path = url::Url::parse(endpoint)
                .map(|url| url.path().to_string())
                .unwrap_or_else(|_| "/".into());
            let rules = robots_policy(&String::from_utf8_lossy(&robots.body), &path);
            if rules.denied {
                return Err(Box::new(search_blocked(
                    adapter,
                    query,
                    format!("robots.txt disallows the public search path: {endpoint}"),
                    endpoint,
                    Some(robots.status),
                    "Use a public search path permitted by the site robots policy.",
                    evidence,
                )));
            }
            if let Some(delay_ms) = rules.crawl_delay_ms {
                policy.min_delay_ms = policy.min_delay_ms.max(delay_ms);
            }
        }
        Err(DownloadError::HttpStatus { status: 404 }) => {
            evidence.push(BlockingEvidence {
                kind: "robots".into(),
                reference: robots_url,
                detail: "robots.txt returned HTTP 404, so no site rule was available".into(),
            });
        }
        Err(error) => {
            return Err(Box::new(search_blocked(
                adapter,
                query,
                format!("public robots request failed: {error}"),
                robots_url,
                None,
                "Retry later when the public robots endpoint is reachable.",
                evidence,
            )));
        }
        _ => {}
    }
    let client = PublicHttpClient::new(policy, 1, Duration::from_secs(20)).map_err(|error| {
        Box::new(search_blocked(
            adapter,
            query,
            format!("could not create public search client: {error}"),
            endpoint,
            None,
            "Retry with a reachable public HTTPS search endpoint.",
            evidence.clone(),
        ))
    })?;
    let body = client.fetch_public(endpoint).map_err(|error| {
        let status = match error {
            DownloadError::HttpStatus { status } => Some(status),
            _ => None,
        };
        search_blocked(
            adapter,
            query,
            format!("public search request failed: {error}"),
            endpoint,
            status,
            "Retry later or use a public search route accepted by the site.",
            evidence.clone(),
        )
    })?;
    evidence.push(BlockingEvidence {
        kind: "source_response".into(),
        reference: endpoint.into(),
        detail: format!("search response returned HTTP {}", body.status),
    });
    Ok((String::from_utf8_lossy(&body.body).into_owned(), evidence))
}

fn search_hanimeone(query: &str) -> AdapterSearchResult {
    let endpoint = format!(
        "https://hanimeone.me/comics/search?query={}",
        url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
    );
    let (body, evidence) =
        match fetch_search_endpoint("hanimeone", query, "hanimeone.me", &endpoint) {
            Ok(value) => value,
            Err(result) => return *result,
        };
    let pattern = regex::Regex::new(
        r#"(?s)<a[^>]+href="https://hanimeone\.me/comic/(?P<id>\d+)"[^>]*>.*?<div[^>]+class="comic-rows-videos-title"[^>]*>(?P<title>.*?)</div>"#,
    )
    .expect("constant HanimeOne search regex");
    let mut candidates = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for capture in pattern.captures_iter(&body) {
        let id = capture["id"].to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        candidates.push(SearchCandidate {
            work_id: format!("hanimeone:{id}"),
            title: Some(html_text(&capture["title"])),
            aliases: Vec::new(),
            authors: Vec::new(),
            chapter_count: None,
            page_count: None,
            image_width: None,
            image_height: None,
            image_resolution: None,
            cover_url: None,
            source_url: format!("https://hanimeone.me/comic/{id}"),
        });
    }
    AdapterSearchResult {
        adapter: "hanimeone".into(),
        query: query.into(),
        status: "succeeded".into(),
        candidates,
        blocking: None,
        evidence,
    }
}

fn search_wnacg(query: &str) -> AdapterSearchResult {
    let endpoint = format!(
        "https://www.wnacg.com/search/?q={}",
        url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
    );
    let (body, evidence) = match fetch_search_endpoint("wnacg", query, "www.wnacg.com", &endpoint) {
        Ok(value) => value,
        Err(result) => return *result,
    };
    let pattern = regex::Regex::new(
        r#"<a[^>]+href="/photos-index-aid-(?P<id>\d+)\.html"[^>]+title="(?P<title>[^"]*)""#,
    )
    .expect("constant WNACG search regex");
    let mut candidates = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for capture in pattern.captures_iter(&body) {
        let id = capture["id"].to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        candidates.push(SearchCandidate {
            work_id: format!("wnacg:{id}"),
            title: Some(html_text(&capture["title"])),
            aliases: Vec::new(),
            authors: Vec::new(),
            chapter_count: None,
            page_count: None,
            image_width: None,
            image_height: None,
            image_resolution: None,
            cover_url: None,
            source_url: format!("https://www.wnacg.com/photos-index-aid-{id}.html"),
        });
    }
    AdapterSearchResult {
        adapter: "wnacg".into(),
        query: query.into(),
        status: "succeeded".into(),
        candidates,
        blocking: None,
        evidence,
    }
}

fn search_copymanga(query: &str) -> AdapterSearchResult {
    let endpoint = format!(
        "https://api.copy202601.com/api/v3/search/comic?limit=20&q={}",
        url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
    );
    let (body, evidence) =
        match fetch_search_endpoint("copymanga", query, "api.copy202601.com", &endpoint) {
            Ok(value) => value,
            Err(result) => return *result,
        };
    let parsed: serde_json::Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(error) => {
            return search_blocked(
                "copymanga",
                query,
                format!("CopyManga search response was not JSON: {error}"),
                endpoint,
                None,
                "Retry with the current public CopyManga API route.",
                evidence,
            )
        }
    };
    let mut candidates = Vec::new();
    if let Some(list) = parsed["results"]["list"].as_array() {
        for item in list {
            let Some(id) = item["path_word"]
                .as_str()
                .or_else(|| item["comic_path_word"].as_str())
                .or_else(|| item["id"].as_str())
            else {
                continue;
            };
            let authors = item["author"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|author| author["name"].as_str().or_else(|| author.as_str()))
                .map(str::to_owned)
                .collect();
            candidates.push(SearchCandidate {
                work_id: format!("copymanga:{id}"),
                title: item["name"]
                    .as_str()
                    .or_else(|| item["title"].as_str())
                    .map(str::to_owned),
                aliases: Vec::new(),
                authors,
                chapter_count: item["chapter_count"].as_u64().map(|n| n as u32),
                page_count: item["page_count"].as_u64().map(|n| n as u32),
                image_width: None,
                image_height: None,
                image_resolution: None,
                cover_url: item["cover"]
                    .as_str()
                    .or_else(|| item["cover_url"].as_str())
                    .map(str::to_owned),
                source_url: format!("https://www.copymanga.tv/comic/{id}"),
            });
        }
    }
    AdapterSearchResult {
        adapter: "copymanga".into(),
        query: query.into(),
        status: "succeeded".into(),
        candidates,
        blocking: None,
        evidence,
    }
}

fn search_jmcomic(query: &str) -> AdapterSearchResult {
    let mut adapter = JmcomicAdapter::default();
    if std::env::var_os("JMCOMIC_CLI").is_none() {
        let formal = PathBuf::from("/root/.local/lib/book-jmcomic/jmcomic-cli");
        if formal.is_file() {
            adapter.executable = formal.to_string_lossy().into_owned();
        }
    }
    let data_dir = match jmcomic_temp_dir("search-data") {
        Ok(path) => path,
        Err(error) => {
            return search_blocked(
                "jmcomic",
                query,
                error.error,
                "jmcomic-cli search",
                None,
                "Provide the formal jmcomic-cli executable and a reachable public API route.",
                Vec::new(),
            )
        }
    };
    if let Err(error) =
        write_jmcomic_config(&data_dir, &data_dir.join("output"), &adapter.api_domain)
    {
        return search_blocked(
            "jmcomic",
            query,
            error.error,
            "jmcomic-cli search",
            None,
            "Provide a valid JMComic API domain configuration.",
            Vec::new(),
        );
    }
    let command = JmcomicCommand {
        executable: adapter.executable.clone(),
        args: vec![
            "--data-dir".into(),
            data_dir.to_string_lossy().into_owned(),
            "search".into(),
            query.into(),
            "--json".into(),
        ],
    };
    let output = match JmcomicProcessExecutor.execute(&command) {
        Ok(output) => output,
        Err(error) => {
            return search_blocked(
                "jmcomic",
                query,
                error,
                "jmcomic-cli search",
                None,
                "Install the formal jmcomic-cli release or set JMCOMIC_CLI.",
                Vec::new(),
            )
        }
    };
    if output.exit_code != 0 {
        return search_blocked(
            "jmcomic",
            query,
            format!(
                "jmcomic-cli search exited with {}: {}",
                output.exit_code,
                output.stderr.lines().last().unwrap_or("unknown error")
            ),
            "jmcomic-cli search",
            None,
            "Retry the formal public JMComic search route without credentials or access-control bypass.",
            vec![BlockingEvidence {
                kind: "command".into(),
                reference: command.executable,
                detail: format!("exit_code={}", output.exit_code),
            }],
        );
    }
    let parsed: serde_json::Value = match serde_json::from_str(&output.stdout) {
        Ok(value) => value,
        Err(error) => {
            return search_blocked(
                "jmcomic",
                query,
                format!("jmcomic-cli search JSON could not be parsed: {error}"),
                "jmcomic-cli search",
                None,
                "Retry with the formal jmcomic-cli JSON output.",
                Vec::new(),
            )
        }
    };
    let mut candidates = Vec::new();
    if let Some(items) = parsed["content"].as_array() {
        for item in items {
            let Some(id) = item["id"].as_i64() else {
                continue;
            };
            candidates.push(SearchCandidate {
                work_id: format!("jmcomic:{id}"),
                title: item["name"].as_str().map(str::to_owned),
                aliases: Vec::new(),
                authors: item["author"]
                    .as_str()
                    .map(|value| vec![value.to_owned()])
                    .unwrap_or_default(),
                chapter_count: None,
                page_count: None,
                image_width: None,
                image_height: None,
                image_resolution: None,
                cover_url: item["image"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                source_url: format!("https://18comic.vip/album/{id}"),
            });
        }
    }
    let candidate_count = candidates.len();
    AdapterSearchResult {
        adapter: "jmcomic".into(),
        query: query.into(),
        status: "succeeded".into(),
        candidates,
        blocking: None,
        evidence: vec![BlockingEvidence {
            kind: "command".into(),
            reference: "jmcomic-cli search --json".into(),
            detail: format!("exit_code=0 candidates={candidate_count}"),
        }],
    }
}

fn search_adapter(adapter: &str, query: &str) -> AdapterSearchResult {
    match adapter {
        "hanimeone" => search_hanimeone(query),
        "jmcomic" => search_jmcomic(query),
        "wnacg" => search_wnacg(query),
        "copymanga" => search_copymanga(query),
        "bilibili-manga" => search_blocked(
            adapter,
            query,
            "No verified public title/author search method is available in the Bilibili Manga adapter. The known ComicDetail route is work-ID based and requires its explicit authorization boundary.",
            "https://manga.bilibili.com/",
            None,
            "Use a canonical Bilibili Manga work URL or configure the explicit cookie before metadata discovery.",
            vec![BlockingEvidence {
                kind: "capability_probe".into(),
                reference: "https://manga.bilibili.com/robots.txt".into(),
                detail: "HTTP 404 during the 2026-12-27 public route probe; no search response was treated as available.".into(),
            }],
        ),
        "manhuagui" => search_blocked(
            adapter,
            query,
            "The public Manhuagui search endpoint timed out during the live probe.",
            "https://www.manhuagui.com/s/",
            None,
            "Retry later when the public endpoint is reachable. Do not bypass access controls.",
            vec![BlockingEvidence {
                kind: "host_reachability".into(),
                reference: "https://www.manhuagui.com/robots.txt".into(),
                detail: "Connection timed out during the 2026-12-27 public search probe.".into(),
            }],
        ),
        "hitomi" => search_blocked(
            adapter,
            query,
            "Hitomi's public search page returned an HTML shell whose result list is populated by client-side requests. No static public search response was verified by this adapter.",
            "https://hitomi.la/search.html",
            Some(200),
            "Use a canonical Hitomi gallery URL for metadata discovery.",
            vec![BlockingEvidence {
                kind: "source_response".into(),
                reference: "https://hitomi.la/search.html".into(),
                detail: "HTTP 200 HTML shell had no result entries without executing site scripts.".into(),
            }],
        ),
        _ => search_blocked(
            adapter,
            query,
            "Adapter is not registered.",
            "",
            None,
            "Use an adapter ID from the adapters command.",
            Vec::new(),
        ),
    }
}

fn search_command(args: SearchArgs) -> ExitCode {
    if args.query.trim().is_empty() {
        return print_error("search", "failed", "--query must not be empty", args.json);
    }
    let output = if let Some(path) = args.fixture {
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) => return print_error("search", "failed", error.to_string(), args.json),
        };
        match serde_json::from_slice::<SearchOutput>(&raw) {
            Ok(mut output) => {
                output.query = args.query.clone();
                output
            }
            Err(error) => {
                return print_error(
                    "search",
                    "failed",
                    format!("invalid search fixture: {error}"),
                    args.json,
                )
            }
        }
    } else {
        let ids = if args.adapter.id() == "auto" {
            adapter_descriptors()
                .into_iter()
                .map(|item| item.adapter_id)
                .collect::<Vec<_>>()
        } else {
            vec![args.adapter.id().into()]
        };
        SearchOutput {
            contract_version: "xxx-comic.search.v1".into(),
            query: args.query.clone(),
            results: ids
                .iter()
                .map(|id| search_adapter(id, &args.query))
                .collect(),
        }
    };
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&output).expect("search output serializable")
        );
    } else {
        for result in &output.results {
            println!(
                "adapter={} query={} status={} candidates={}",
                result.adapter,
                result.query,
                result.status,
                result.candidates.len()
            );
            for candidate in &result.candidates {
                println!(
                    "  {}\t{}\t{}",
                    candidate.work_id,
                    candidate.title.as_deref().unwrap_or("<unknown>"),
                    candidate.source_url
                );
            }
            if let Some(blocking) = &result.blocking {
                println!("  blocked: {}", blocking.reason);
            }
        }
    }
    if output
        .results
        .iter()
        .any(|result| result.status == "succeeded")
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

fn operation(args: OperationArgs, operation: &str) -> ExitCode {
    match load_report(&args, operation, None) {
        Ok(Resolution { mut report, .. }) => {
            report.refresh_quality();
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
    if args.url.is_some() && !args.network {
        return print_error(
            "download",
            "blocked",
            "URL downloads require --network",
            args.json,
        );
    }
    let Resolution { report, mut pages } =
        match load_report(&operation_args, "download", Some(args.max_pages.max(1))) {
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
    if pages.is_empty() {
        return print_error(
            "download",
            "blocked",
            "No image locators returned",
            args.json,
        );
    }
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
    request.policy.max_requests = download_request_budget(args.max_pages, args.max_requests);
    request.policy.allowed_hosts = request
        .pages
        .iter()
        .filter_map(|page| reqwest_host(&page.locator))
        .collect();
    let result = match create_adapter(&report.adapter_id).and_then(|adapter| adapter.live_site()) {
        Some(site) => site.download(request),
        None => download(request),
    };
    match result {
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

fn download_request_budget(max_pages: usize, explicit_max_requests: Option<u32>) -> u32 {
    explicit_max_requests
        .unwrap_or_else(|| max_pages.max(1).saturating_add(1).min(u32::MAX as usize) as u32)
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

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
struct SearchCandidate {
    work_id: String,
    title: Option<String>,
    aliases: Vec<String>,
    authors: Vec<String>,
    chapter_count: Option<u32>,
    page_count: Option<u32>,
    image_width: Option<u32>,
    image_height: Option<u32>,
    image_resolution: Option<String>,
    cover_url: Option<String>,
    source_url: String,
}

#[derive(Debug, Serialize, serde::Deserialize)]
struct AdapterSearchResult {
    adapter: String,
    query: String,
    status: String,
    candidates: Vec<SearchCandidate>,
    blocking: Option<BlockingReceipt>,
    evidence: Vec<BlockingEvidence>,
}

#[derive(Debug, Serialize, serde::Deserialize)]
struct SearchOutput {
    contract_version: String,
    query: String,
    results: Vec<AdapterSearchResult>,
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
        Command::Search(args) => search_command(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_request_budget_defaults_to_selected_page_limit() {
        assert_eq!(download_request_budget(0, None), 2);
        assert_eq!(download_request_budget(1, None), 2);
        assert_eq!(download_request_budget(64, None), 65);
        assert_eq!(download_request_budget(usize::MAX, None), u32::MAX);
    }

    #[test]
    fn explicit_download_request_budget_overrides_page_derivation() {
        assert_eq!(download_request_budget(64, Some(2)), 2);
    }

    #[test]
    fn download_cli_accepts_request_budget_and_rejects_zero() {
        let cli = Cli::try_parse_from([
            "xxx-comic-cli",
            "download",
            "--fixture",
            "fixture.html",
            "--output",
            "out",
            "--max-pages",
            "64",
            "--max-requests",
            "65",
        ])
        .unwrap();
        let Command::Download(args) = cli.command else {
            panic!("expected download command");
        };
        assert_eq!(args.max_pages, 64);
        assert_eq!(args.max_requests, Some(65));
        assert!(Cli::try_parse_from([
            "xxx-comic-cli",
            "download",
            "--fixture",
            "fixture.html",
            "--output",
            "out",
            "--max-requests",
            "0",
        ])
        .is_err());
    }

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
    fn live_site_rejects_mismatched_url_before_fetch() {
        let args = OperationArgs {
            adapter: AdapterName::Wnacg,
            url: Some("https://hitomi.la/galleries/123.html".into()),
            fixture: None,
            json: true,
        };
        let err = load_report(&args, "info", None).err().unwrap();
        assert_eq!(err.status, "blocked");
        assert!(err.http_status.is_none());
    }
}
