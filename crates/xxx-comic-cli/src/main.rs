use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use xxx_comic_core::download::{
    download, pages_from_edition, validate_image, DownloadManifest, DownloadRequest,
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
        writes: Writes {
            performed: !writes.is_empty(),
            paths: writes,
        },
    })
    .expect("CLI error serializable")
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
) -> Result<ProbeReport, (String, &'static str)> {
    let (source_url, html, policy) = if let Some(path) = &args.fixture {
        let html = fs::read_to_string(path)
            .map_err(|error| (format!("failed to read fixture: {error}"), "failed"))?;
        let source_url = if args.adapter.id() == "auto" {
            descriptor("hanimeone").expect("registered").fixture_url
        } else {
            descriptor(args.adapter.id())
                .ok_or_else(|| {
                    (
                        format!("adapter is not registered: {}", args.adapter.id()),
                        "failed",
                    )
                })?
                .fixture_url
        };
        (source_url.to_string(), html, FetchPolicy::offline())
    } else if let Some(url) = &args.url {
        return Err((format!("network discovery is disabled in this CLI invocation, URL was not requested: {url}"), "blocked"));
    } else {
        return Err(("missing --fixture <path> or --url <URL>".into(), "failed"));
    };
    let selected = if args.adapter.id() == "auto" {
        adapter_for_url(&source_url)
            .map(|(_, adapter)| adapter)
            .ok_or_else(|| {
                (
                    format!("no registered adapter matches fixture URL: {source_url}"),
                    "failed",
                )
            })?
    } else {
        create_adapter(args.adapter.id()).ok_or_else(|| {
            (
                format!("adapter is not registered: {}", args.adapter.id()),
                "failed",
            )
        })?
    };
    selected
        .probe_html(&source_url, &html, &policy)
        .map_err(|error| (error.to_string(), "failed"))
        .map(|mut report| {
            report.operation = operation.into();
            report
                .stage_receipts
                .iter_mut()
                .for_each(|receipt| receipt.operation = operation.into());
            report
        })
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
            ExitCode::SUCCESS
        }
        Err((error, status)) => print_error(operation, status, error, args.json),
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
        Err((error, status)) => return print_error("download", status, error, args.json),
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
        if !(adult && age_declared) {
            return print_error(
                "download",
                "blocked",
                "HanimeOne requires both an explicit age declaration and adult work metadata",
                args.json,
            );
        }
    }
    let mut request = DownloadRequest {
        edition_id: edition.edition_id.clone(),
        source_provenance: vec![edition.provenance.clone()],
        pages: pages_from_edition(&edition),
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
