use crate::adapter::{AdapterError, ComicAdapter};
use crate::model::{
    AdapterCapability, Chapter, Edition, EvidenceKind, EvidenceRef, FetchPolicy, Metadata,
    Provenance, Work,
};
use crate::report::{AdapterExecutionReport, ProbeReport, ProbeStatus};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Stable boundary to the existing formal jmcomic CLI. Site-specific request
/// signing, response decryption, image URL construction and unscrambling remain
/// inside that CLI. This crate consumes only its JSON and command receipts.
#[derive(Debug, Clone)]
pub struct JmcomicAdapter {
    pub executable: String,
    pub api_domain: String,
}

impl Default for JmcomicAdapter {
    fn default() -> Self {
        Self {
            executable: std::env::var("JMCOMIC_CLI").unwrap_or_else(|_| "jmcomic-cli".into()),
            api_domain: std::env::var("JMCOMIC_API_DOMAIN")
                .unwrap_or_else(|_| "www.cdnhth.net".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JmcomicCommand {
    pub executable: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub trait JmcomicExecutor: Send + Sync {
    fn execute(&self, command: &JmcomicCommand) -> Result<CommandOutput, String>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DisabledJmcomicExecutor;

impl JmcomicExecutor for DisabledJmcomicExecutor {
    fn execute(&self, _: &JmcomicCommand) -> Result<CommandOutput, String> {
        Err("execution disabled by default".into())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmcomicInfo {
    id: i64,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    chapter_infos: Vec<JmcomicChapterInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmcomicChapterInfo {
    chapter_id: i64,
    chapter_title: String,
    order: i64,
}

impl JmcomicAdapter {
    pub fn command_for(&self, source_url: &str) -> Result<JmcomicCommand, AdapterError> {
        self.command_for_info(source_url)
    }

    pub fn command_for_info(&self, source_url: &str) -> Result<JmcomicCommand, AdapterError> {
        self.validate_configuration()?;
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        let id = extract_id(source_url)?;
        Ok(JmcomicCommand {
            executable: self.executable.clone(),
            args: vec!["info".into(), id.into(), "--json".into()],
        })
    }

    pub fn command_for_download(
        &self,
        source_url: &str,
        chapter_id: &str,
        data_dir: &str,
        output_dir: &str,
    ) -> Result<JmcomicCommand, AdapterError> {
        self.validate_configuration()?;
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        let comic_id = extract_id(source_url)?;
        if chapter_id.trim().is_empty() || chapter_id.chars().any(|c| !c.is_ascii_digit()) {
            return Err(AdapterError::Parse("invalid JMComic chapter id".into()));
        }
        if data_dir.is_empty() || output_dir.is_empty() {
            return Err(AdapterError::Parse(
                "JMComic delegation paths must be non-empty".into(),
            ));
        }
        Ok(JmcomicCommand {
            executable: self.executable.clone(),
            args: vec![
                "--data-dir".into(),
                data_dir.into(),
                "--output".into(),
                output_dir.into(),
                "download".into(),
                comic_id.into(),
                "--chapter".into(),
                chapter_id.into(),
            ],
        })
    }

    pub fn delegate_info<E: JmcomicExecutor>(
        &self,
        source_url: &str,
        executor: &E,
        authorized: bool,
    ) -> Result<ProbeReport, AdapterError> {
        let command = self.command_for_info(source_url)?;
        let mut report = self.base_report(source_url)?;
        if !authorized {
            report.status = ProbeStatus::Blocked;
            report
                .errors
                .push("JMComic CLI delegation requires explicit authorization".into());
            report.add_stage_receipt("delegate", "jmcomic_info", ProbeStatus::Blocked, None);
            return Ok(report);
        }
        let output = executor.execute(&command).map_err(AdapterError::Parse)?;
        self.report_from_info_output(source_url, &command, output)
    }

    pub fn report_from_info_output(
        &self,
        source_url: &str,
        command: &JmcomicCommand,
        output: CommandOutput,
    ) -> Result<ProbeReport, AdapterError> {
        let mut report = self.base_report(source_url)?;
        let status = if output.exit_code == 0 {
            ProbeStatus::Succeeded
        } else {
            ProbeStatus::Failed
        };
        if output.exit_code == 0 {
            let parsed = serde_json::from_str::<JmcomicInfo>(&output.stdout)
                .map_err(|error| AdapterError::Parse(format!("jmcomic-cli info JSON: {error}")))?;
            self.apply_info(&mut report, source_url, parsed)?;
        } else {
            report.errors.push(format!(
                "jmcomic-cli info exited with {}: {}",
                output.exit_code,
                summary(&output.stderr)
            ));
        }
        report.status = status.clone();
        report.adapter_reports.push(AdapterExecutionReport {
            adapter_id: self.id().into(),
            operation: "jmcomic_info".into(),
            status: status.clone(),
            entrypoint: command.executable.clone(),
            exit_code: Some(output.exit_code),
            stdout_summary: Some(summary(&output.stdout)),
            stderr_summary: Some(summary(&output.stderr)),
            authorized: true,
            network_calls: 2,
            downloaded_bytes: 0,
            unvisited: vec!["downloads".into(), "exports".into()],
            writes: report.writes.clone(),
        });
        report.add_stage_receipt("delegate", "jmcomic_info", status, Some(output.exit_code));
        Ok(report)
    }

    pub fn report_from_info_json(
        &self,
        source_url: &str,
        json: &str,
    ) -> Result<ProbeReport, AdapterError> {
        let mut report = self.base_report(source_url)?;
        let parsed = serde_json::from_str::<JmcomicInfo>(json)
            .map_err(|error| AdapterError::Parse(format!("jmcomic-cli info JSON: {error}")))?;
        self.apply_info(&mut report, source_url, parsed)?;
        report.status = ProbeStatus::Succeeded;
        report.evidence.push(crate::report::ProbeEvidence {
            kind: EvidenceKind::OfflineFixture,
            reference: "fixtures/jmcomic/info-12345.json".into(),
            fields_supported: vec![
                "work_id".into(),
                "title".into(),
                "chapter_ids".into(),
                "chapter_titles".into(),
            ],
        });
        Ok(report)
    }

    fn validate_configuration(&self) -> Result<(), AdapterError> {
        if self.executable.trim().is_empty() || self.executable.chars().any(|c| c.is_control()) {
            return Err(AdapterError::Parse("invalid jmcomic executable".into()));
        }
        if !is_safe_host(&self.api_domain) {
            return Err(AdapterError::Parse("invalid JMComic API host".into()));
        }
        Ok(())
    }

    fn apply_info(
        &self,
        report: &mut ProbeReport,
        source_url: &str,
        info: JmcomicInfo,
    ) -> Result<(), AdapterError> {
        let id = extract_id(source_url)?;
        if info.id.to_string() != id {
            return Err(AdapterError::Parse(format!(
                "jmcomic-cli info returned id {}, expected {id}",
                info.id
            )));
        }
        let provenance = self.provenance(source_url, EvidenceKind::SourceResponse);
        let metadata = Metadata {
            title: Some(info.name.clone()),
            authors: info.author,
            tags: info.tags,
            description: if info.description.is_empty() {
                None
            } else {
                Some(info.description)
            },
            ..Metadata::default()
        };
        let work = Work {
            work_id: format!("jmcomic:{id}"),
            title: Some(info.name.clone()),
            metadata: metadata.clone(),
            provenance: provenance.clone(),
        };
        let chapters = info
            .chapter_infos
            .into_iter()
            .map(|chapter| Chapter {
                chapter_id: chapter.chapter_id.to_string(),
                ordinal: u32::try_from(chapter.order).ok(),
                title: Some(chapter.chapter_title),
                entry_url: format!(
                    "https://{}/chapter?id={}",
                    self.api_domain, chapter.chapter_id
                ),
                pages: Vec::new(),
                provenance: provenance.clone(),
            })
            .collect::<Vec<_>>();
        let edition = Edition {
            edition_id: format!("jmcomic:{id}:default"),
            work_id: work.work_id.clone(),
            label: Some("jmcomic-cli public API edition".into()),
            language: None,
            chapters,
            cover: None,
            metadata,
            provenance,
        };
        report.work = Some(work);
        report.edition = Some(edition);
        report.capabilities_used = self
            .capabilities()
            .into_iter()
            .map(|cap| format!("{cap:?}"))
            .collect();
        report.evidence.push(crate::report::ProbeEvidence {
            kind: EvidenceKind::SourceResponse,
            reference: "jmcomic-cli info --json".into(),
            fields_supported: vec![
                "work_id".into(),
                "title".into(),
                "authors".into(),
                "tags".into(),
                "chapter_ids".into(),
                "chapter_titles".into(),
            ],
        });
        report.limitations.push(
            "Page image locators are resolved by the formal jmcomic-cli download command because its chapter API response and image unscrambling are site-specific.".into(),
        );
        Ok(())
    }

    fn provenance(&self, source_url: &str, kind: EvidenceKind) -> Provenance {
        Provenance {
            adapter_id: self.id().into(),
            source_url: source_url.into(),
            observed_at: None,
            evidence: vec![EvidenceRef {
                kind,
                reference: "jmcomic-cli info --json".into(),
                fields_supported: vec!["public_metadata".into(), "chapters".into()],
            }],
        }
    }

    fn base_report(&self, source_url: &str) -> Result<ProbeReport, AdapterError> {
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        let id = extract_id(source_url)?;
        let provenance = self.provenance(source_url, EvidenceKind::UserInput);
        let work = Work {
            work_id: format!("jmcomic:{id}"),
            title: None,
            metadata: Metadata::default(),
            provenance: provenance.clone(),
        };
        let edition = Edition {
            edition_id: format!("jmcomic:{id}:default"),
            work_id: work.work_id.clone(),
            label: Some("jmcomic-cli public API edition".into()),
            language: None,
            chapters: Vec::new(),
            cover: None,
            metadata: Metadata::default(),
            provenance,
        };
        let mut report = ProbeReport::empty(self.id(), ProbeStatus::Partial);
        report.work = Some(work);
        report.edition = Some(edition);
        report.capabilities_used = self
            .capabilities()
            .into_iter()
            .map(|cap| format!("{cap:?}"))
            .collect();
        Ok(report)
    }
}

impl ComicAdapter for JmcomicAdapter {
    fn id(&self) -> &'static str {
        "jmcomic"
    }

    fn matches_url(&self, url: &str) -> bool {
        Regex::new(r"^https://(?:www\.)?(?:18comic|jmcomic)\.(?:vip|org)/(?:album|photo|comic)/\d+(?:[/?#]|$)")
            .expect("constant JMComic URL regex")
            .is_match(url)
    }

    fn capabilities(&self) -> Vec<AdapterCapability> {
        vec![
            AdapterCapability::IdentifyWork,
            AdapterCapability::IdentifyEdition,
            AdapterCapability::ListChapters,
            AdapterCapability::ListAssets,
            AdapterCapability::FetchMetadata,
            AdapterCapability::Search,
            AdapterCapability::DelegateToExistingCli,
            AdapterCapability::Download,
            AdapterCapability::Export,
        ]
    }

    fn probe_html(
        &self,
        source_url: &str,
        html: &str,
        _: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        if html.trim_start().starts_with('{') {
            return self.report_from_info_json(source_url, html);
        }
        let mut report = self.base_report(source_url)?;
        let lowered = html.to_ascii_lowercase();
        if lowered.contains("domain-for-sale")
            || lowered.contains("domain for sale")
            || lowered.contains("domain parking")
            || lowered.contains("parked domain")
        {
            report.status = ProbeStatus::Blocked;
            report.errors.push(
                "The current public JMComic response is a domain-parking page, not a work page."
                    .into(),
            );
            report.next_actions.push(
                "Use the confirmed API route through jmcomic-cli info <COMIC_ID> --json before enabling downloads.".into(),
            );
            report.add_stage_receipt("adapter", "parked_domain", ProbeStatus::Blocked, None);
        }
        Ok(report)
    }
}

fn extract_id(source_url: &str) -> Result<&str, AdapterError> {
    Regex::new(r"/(?:album|photo|comic)/(\d+)(?:[/?#]|$)")
        .expect("constant JMComic id regex")
        .captures(source_url)
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str())
        .ok_or(AdapterError::MissingField("JMComic site id"))
}

fn is_safe_host(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('.')
        && !value.ends_with('.')
        && !value.contains("..")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn summary(value: &str) -> String {
    value.chars().take(256).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        output: Result<CommandOutput, String>,
    }

    impl JmcomicExecutor for Fake {
        fn execute(&self, _: &JmcomicCommand) -> Result<CommandOutput, String> {
            self.output.clone()
        }
    }

    const INFO: &str = r#"{
      "id": 12345,
      "name": "fixture title",
      "description": "fixture description",
      "author": ["fixture author"],
      "tags": ["fixture"],
      "chapterInfos": [{"chapterId": 12345, "chapterTitle": "第1话", "order": 1}]
    }"#;

    #[test]
    fn command_is_fixed_argv() {
        let c = JmcomicAdapter::default()
            .command_for("https://18comic.vip/album/12345")
            .unwrap();
        assert_eq!(c.args, vec!["info", "12345", "--json"]);
    }

    #[test]
    fn download_command_has_no_id_flag_and_uses_chapter() {
        let c = JmcomicAdapter::default()
            .command_for_download(
                "https://18comic.vip/album/12345",
                "12345",
                "/tmp/data",
                "/tmp/out",
            )
            .unwrap();
        assert_eq!(
            c.args,
            vec![
                "--data-dir",
                "/tmp/data",
                "--output",
                "/tmp/out",
                "download",
                "12345",
                "--chapter",
                "12345"
            ]
        );
        assert!(!c.args.iter().any(|arg| arg == "--id"));
    }

    #[test]
    fn info_json_populates_work_and_chapters() {
        let report = JmcomicAdapter::default()
            .report_from_info_json("https://18comic.vip/album/12345", INFO)
            .unwrap();
        assert_eq!(report.status, ProbeStatus::Succeeded);
        assert_eq!(report.work.unwrap().title.as_deref(), Some("fixture title"));
        assert_eq!(report.edition.unwrap().chapters.len(), 1);
    }

    #[test]
    fn malformed_info_json_is_an_error() {
        let error = JmcomicAdapter::default()
            .report_from_info_json("https://18comic.vip/album/12345", "{}");
        assert!(error.is_err());
    }

    #[test]
    fn fake_success_and_failure_are_receipted() {
        let a = JmcomicAdapter::default();
        let ok = a
            .delegate_info(
                "https://18comic.vip/album/12345",
                &Fake {
                    output: Ok(CommandOutput {
                        exit_code: 0,
                        stdout: INFO.into(),
                        stderr: String::new(),
                    }),
                },
                true,
            )
            .unwrap();
        assert_eq!(ok.status, ProbeStatus::Succeeded);
        assert_eq!(ok.adapter_reports[0].exit_code, Some(0));
        let bad = a
            .delegate_info(
                "https://18comic.vip/album/12345",
                &Fake {
                    output: Ok(CommandOutput {
                        exit_code: 3,
                        stdout: String::new(),
                        stderr: "bad".into(),
                    }),
                },
                true,
            )
            .unwrap();
        assert_eq!(bad.status, ProbeStatus::Failed);
    }

    #[test]
    fn unauthorized_does_not_execute() {
        let r = JmcomicAdapter::default()
            .delegate_info(
                "https://18comic.vip/album/12345",
                &Fake {
                    output: Err("called".into()),
                },
                false,
            )
            .unwrap();
        assert_eq!(r.status, ProbeStatus::Blocked);
    }

    #[test]
    fn rejects_untrusted_jmcomic_hosts_and_schemes() {
        let adapter = JmcomicAdapter::default();
        for url in [
            "https://18comic.evil.example/album/12345",
            "https://evil18comic.example/album/12345",
            "https://18comic.evil/album/12345",
            "https://jmcomic.example/album/12345",
            "ftp://18comic.vip/album/12345",
            "https://18comic.vip/album/12345x",
        ] {
            assert!(!adapter.matches_url(url), "unexpected match: {url}");
            assert!(
                adapter.command_for(url).is_err(),
                "unexpected command: {url}"
            );
        }
    }
}
