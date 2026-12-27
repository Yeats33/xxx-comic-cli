use clap::{Parser, Subcommand, ValueEnum};
use std::fs;
use xxx_comic_core::{
    registry::{adapter_descriptors, adapter_for_url, create_adapter, descriptor},
    report::{ProbeReport, ProbeStatus},
    FetchPolicy,
};

#[derive(Debug, Parser)]
#[command(
    name = "xxx-comic-cli",
    version,
    about = "站点无关的只读漫画元数据 CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 列出已注册适配器与能力
    Adapters,
    /// 对公开作品入口做只读元数据探针
    Probe {
        #[arg(long, value_enum, default_value_t = AdapterName::Auto)]
        adapter: AdapterName,
        #[arg(long, conflicts_with = "fixture")]
        url: Option<String>,
        #[arg(long, conflicts_with = "url")]
        fixture: Option<String>,
        #[arg(long)]
        json: bool,
    },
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

fn print_error_report(adapter: &AdapterName, status: ProbeStatus, error: impl Into<String>) {
    let mut report = ProbeReport::empty(adapter.id(), status);
    report.errors.push(error.into());
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("error report is serializable")
    );
}

fn adapters() {
    for item in adapter_descriptors() {
        let capabilities = item
            .capabilities
            .into_iter()
            .map(|capability| format!("{capability:?}"))
            .collect::<Vec<_>>()
            .join(",");
        let policy = serde_json::to_string(&item.default_fetch_policy)
            .expect("fetch policy is serializable");
        println!(
            "{}\tstatus={}\tcapabilities={}\tofficial_hosts={}\tcandidate_hosts={}\tfixture_url={}\treason={}\tdefault_policy={}",
            item.adapter_id,
            serde_json::to_string(&item.status).expect("status is serializable"),
            capabilities,
            item.official_hosts.join(","),
            item.candidate_hosts.join(","),
            item.fixture_url,
            item.reason,
            policy
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Adapters => adapters(),
        Command::Probe {
            adapter,
            url,
            fixture,
            json,
        } => {
            let (source_url, html, policy) = if let Some(path) = fixture {
                let html = match fs::read_to_string(path) {
                    Ok(html) => html,
                    Err(error) => {
                        if json {
                            print_error_report(
                                &adapter,
                                ProbeStatus::Failed,
                                format!("failed to read fixture: {error}"),
                            );
                        } else {
                            eprintln!("failed to read fixture: {error}");
                        }
                        std::process::exit(1);
                    }
                };
                let source_url = if adapter.id() == "auto" {
                    descriptor("hanimeone")
                        .expect("hanimeone is registered")
                        .fixture_url
                } else {
                    descriptor(adapter.id())
                        .expect("selected adapter is registered")
                        .fixture_url
                };
                (source_url.to_string(), html, FetchPolicy::offline())
            } else if let Some(url) = url {
                if json {
                    print_error_report(
                        &adapter,
                        ProbeStatus::Blocked,
                        format!("network is disabled by this CLI, URL was not requested: {url}"),
                    );
                } else {
                    eprintln!("网络请求未在此轻量 CLI 中自动执行，请先在受控探针中保存脱敏 HTML 后使用 --fixture。\n请求未发出，下载与凭据均未启用。URL={url}");
                }
                std::process::exit(2);
            } else {
                if json {
                    print_error_report(
                        &adapter,
                        ProbeStatus::Failed,
                        "missing --fixture <脱敏 HTML> or --url <URL>",
                    );
                } else {
                    eprintln!("需要 --fixture <脱敏 HTML> 或 --url <URL>");
                }
                std::process::exit(2);
            };
            let selected = if adapter.id() == "auto" {
                adapter_for_url(&source_url)
                    .map(|(_, adapter)| adapter)
                    .ok_or_else(|| {
                        format!("no registered adapter matches fixture URL: {source_url}")
                    })?
            } else {
                create_adapter(adapter.id())
                    .ok_or_else(|| format!("adapter is not registered: {}", adapter.id()))?
            };
            let report = match selected.probe_html(&source_url, &html, &policy) {
                Ok(report) => report,
                Err(error) => {
                    if json {
                        print_error_report(&adapter, ProbeStatus::Failed, error.to_string());
                    } else {
                        eprintln!("probe failed: {error}");
                    }
                    std::process::exit(1);
                }
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("adapter={} status={:?}", report.adapter_id, report.status);
                println!("limitations={}", report.limitations.join(" | "));
            }
        }
    }
    Ok(())
}
