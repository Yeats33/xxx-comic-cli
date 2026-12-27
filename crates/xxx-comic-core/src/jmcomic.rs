use crate::adapter::{AdapterError, ComicAdapter};
use crate::model::{AdapterCapability, Edition, FetchPolicy, Metadata, Provenance, Work};
use crate::report::{AdapterExecutionReport, ProbeReport, ProbeStatus};
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct JmcomicAdapter {
    pub executable: String,
}
impl Default for JmcomicAdapter {
    fn default() -> Self {
        Self {
            executable: "jmcomic-cli".into(),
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

impl JmcomicAdapter {
    pub fn command_for(&self, source_url: &str) -> Result<JmcomicCommand, AdapterError> {
        if self.executable.trim().is_empty() || self.executable.chars().any(|c| c.is_control()) {
            return Err(AdapterError::Parse("invalid jmcomic executable".into()));
        }
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        let id = Regex::new(r"/(?:album|photo|comic)/?(\d+)")
            .unwrap()
            .captures(source_url)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .ok_or(AdapterError::MissingField("JMComic site id"))?;
        Ok(JmcomicCommand {
            executable: self.executable.clone(),
            args: vec!["info".into(), id.into()],
        })
    }
    pub fn delegate_info<E: JmcomicExecutor>(
        &self,
        source_url: &str,
        executor: &E,
        authorized: bool,
    ) -> Result<ProbeReport, AdapterError> {
        let command = self.command_for(source_url)?;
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
        let status = if output.exit_code == 0 {
            ProbeStatus::Succeeded
        } else {
            ProbeStatus::Failed
        };
        report.status = status.clone();
        report.adapter_reports.push(AdapterExecutionReport {
            adapter_id: self.id().into(),
            operation: "jmcomic_info".into(),
            status: status.clone(),
            entrypoint: command.executable,
            exit_code: Some(output.exit_code),
            stdout_summary: Some(summary(&output.stdout)),
            stderr_summary: Some(summary(&output.stderr)),
            authorized: true,
            network_calls: 0,
            downloaded_bytes: 0,
            unvisited: vec![
                "chapters".into(),
                "assets".into(),
                "downloads".into(),
                "exports".into(),
            ],
            writes: report.writes.clone(),
        });
        report.add_stage_receipt("delegate", "jmcomic_info", status, Some(output.exit_code));
        Ok(report)
    }
    fn base_report(&self, source_url: &str) -> Result<ProbeReport, AdapterError> {
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.into()));
        }
        let id = Regex::new(r"/(?:album|photo|comic)/?(\d+)")
            .unwrap()
            .captures(source_url)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .ok_or(AdapterError::MissingField("JMComic site id"))?;
        let provenance = Provenance {
            adapter_id: self.id().into(),
            source_url: source_url.into(),
            observed_at: None,
            evidence: Vec::new(),
        };
        let work = Work {
            work_id: format!("jmcomic:{id}"),
            title: None,
            metadata: Metadata::default(),
            provenance: provenance.clone(),
        };
        let edition = Edition {
            edition_id: format!("jmcomic:{id}:delegated"),
            work_id: work.work_id.clone(),
            label: Some("delegated to existing jmcomic-cli".into()),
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
        report.limitations.push("Delegation never copies jmcomic-core. Info command is explicit and injected for verification.".into());
        report
            .next_actions
            .push("Explicitly authorize jmcomic-cli info delegation before execution".into());
        Ok(report)
    }
}
impl ComicAdapter for JmcomicAdapter {
    fn id(&self) -> &'static str {
        "jmcomic"
    }
    fn matches_url(&self, url: &str) -> bool {
        Regex::new(r"^https?://(?:www\.)?(?:18comic|jmcomic)\.(?:vip|org)/(?:album|photo|comic)/\d+(?:[/?#]|$)").unwrap().is_match(url)
    }
    fn capabilities(&self) -> Vec<AdapterCapability> {
        vec![
            AdapterCapability::IdentifyWork,
            AdapterCapability::IdentifyEdition,
            AdapterCapability::DelegateToExistingCli,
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
                "Confirm a current public domain and require structured jmcomic-cli info <COMIC_ID> JSON before enabling downloads.".into(),
            );
            report.add_stage_receipt("adapter", "parked_domain", ProbeStatus::Blocked, None);
        }
        Ok(report)
    }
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
    #[test]
    fn command_is_fixed_argv() {
        let c = JmcomicAdapter::default()
            .command_for("https://18comic.vip/album/12345")
            .unwrap();
        assert_eq!(c.args, vec!["info", "12345"]);
    }
    #[test]
    fn default_probe_has_no_side_effect() {
        let r = JmcomicAdapter::default()
            .probe_html(
                "https://18comic.vip/album/12345",
                "",
                &FetchPolicy::offline(),
            )
            .unwrap();
        assert!(!r.writes.performed);
        assert!(r.adapter_reports.is_empty());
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
                        stdout: "ok".into(),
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
