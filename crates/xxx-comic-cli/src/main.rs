use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use xxx_comic_core::download::{
    download, pages_from_edition, validate_image, DownloadError, DownloadManifest, DownloadRequest,
    PublicHttpClient,
};
use xxx_comic_core::export::{export_manifest, ExportFormat};
use xxx_comic_core::{
    registry::{adapter_descriptors, adapter_for_url, create_adapter, descriptor},
    report::ProbeReport,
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
}

impl OperationFailure {
    fn failed(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            status: "failed",
            url: None,
            http_status: None,
            next_action: None,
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
    OperationFailure::blocked(
        format!("public URL fetch failed: {error}"),
        url,
        http_status.copied(),
        "Provide a public static HTML or JSON endpoint without credentials, scripts, or access-control bypass.",
    )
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
        let client =
            PublicHttpClient::new(policy.clone(), 1, Duration::from_secs(30)).map_err(|error| {
                OperationFailure::blocked(
                    format!("could not create public HTTP client: {error}"),
                    url,
                    None,
                    "Retry with a reachable public HTTPS endpoint.",
                )
            })?;
        let robots_url = format!("https://{host}/robots.txt");
        match client.fetch_public(&robots_url) {
            Ok(robots) if (200..300).contains(&robots.status) => {
                let robots_text = String::from_utf8_lossy(&robots.body);
                let request_path = url::Url::parse(url)
                    .map(|parsed| parsed.path().to_string())
                    .unwrap_or_else(|_| "/".into());
                if robots_denies(&robots_text, &request_path) {
                    return Err(OperationFailure::blocked(
                        format!("robots.txt disallows the public URL path: {url}"),
                        url,
                        Some(robots.status),
                        "Use a public URL permitted by the site robots policy.",
                    ));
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

fn robots_denies(robots: &str, path: &str) -> bool {
    let mut applies = false;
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
                return true;
            }
        }
    }
    false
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
