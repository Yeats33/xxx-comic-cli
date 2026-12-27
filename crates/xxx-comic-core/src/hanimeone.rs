use crate::adapter::{AdapterError, ComicAdapter};
use crate::model::{
    AdapterCapability, Asset, AssetKind, Chapter, Edition, EvidenceKind, EvidenceRef, FetchPolicy,
    Metadata, Page, Provenance, Work,
};
use crate::report::{ProbeReport, ProbeStatus};
use regex::Regex;
use std::collections::BTreeSet;

#[derive(Debug, Default, Clone, Copy)]
pub struct HanimeOneAdapter;

impl ComicAdapter for HanimeOneAdapter {
    fn id(&self) -> &'static str {
        "hanimeone"
    }

    fn matches_url(&self, url: &str) -> bool {
        matches_url(url)
    }

    fn capabilities(&self) -> Vec<AdapterCapability> {
        vec![
            AdapterCapability::IdentifyWork,
            AdapterCapability::IdentifyEdition,
            AdapterCapability::ListChapters,
            AdapterCapability::ListAssets,
            AdapterCapability::FetchMetadata,
        ]
    }

    fn probe_html(
        &self,
        source_url: &str,
        html: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        if !self.matches_url(source_url) {
            return Err(AdapterError::UnsupportedUrl(source_url.to_string()));
        }
        let work_id = extract_id(source_url).ok_or(AdapterError::MissingField("comic id"))?;
        let mut parse_errors = Vec::new();
        let canonical = match extract_meta(html, "canonical") {
            Some(value) if is_hanime_url_for_work(&value, work_id) => value,
            Some(value) => {
                parse_errors.push(format!("ignored canonical outside HanimeOne work: {value}"));
                source_url.to_string()
            }
            None => source_url.to_string(),
        };
        let title = extract_meta_property(html, "og:title")
            .or_else(|| extract_text(html, r#"<span[^>]*class="pretty"[^>]*>(.*?)</span>"#));
        let rating = extract_meta_name(html, "rating");
        let age_declaration = extract_meta_name(html, "age")
            .or_else(|| extract_meta_name(html, "age-verification"))
            .or_else(|| extract_meta_name(html, "age_declaration"));
        let mut metadata = Metadata {
            title: title.clone(),
            ..Metadata::default()
        };
        if let Some(value) = rating {
            metadata.fields.insert("rating".into(), value);
        }
        if let Some(value) = age_declaration {
            metadata.fields.insert("age_declaration".into(), value);
        }
        if let Some(value) = extract_meta_property(html, "og:description") {
            metadata.description = Some(value);
        }
        if let Some(value) = extract_text(html, r#"<span[^>]*class="before"[^>]*>(.*?)</span>"#) {
            metadata.fields.insert("display_before".into(), value);
        }
        if let Some(value) = extract_text(html, r#"<span[^>]*class="after"[^>]*>(.*?)</span>"#) {
            metadata.fields.insert("display_after".into(), value);
        }

        let evidence = vec![EvidenceRef {
            kind: if policy.network_allowed {
                EvidenceKind::SourceResponse
            } else {
                EvidenceKind::OfflineFixture
            },
            reference: if policy.network_allowed {
                "hanimeone-public-html".into()
            } else {
                "fixtures/hanimeone/11973.html".into()
            },
            fields_supported: vec![
                "work_id".into(),
                "title".into(),
                "rating".into(),
                "chapter_entry_urls".into(),
                "asset_locators".into(),
            ],
        }];
        let provenance = || Provenance {
            adapter_id: self.id().into(),
            source_url: canonical.clone(),
            observed_at: None,
            evidence: evidence.clone(),
        };
        let chapter_re = Regex::new(r#"<a\s+href="([^"]*/comic/(\d+)/(\d+))"[^>]*>\s*<img[^>]*(?:data-srcset|data-src)="([^"]+)"[^>]*>"#).expect("constant chapter regex");
        let mut chapters = Vec::new();
        let mut seen = BTreeSet::new();
        for capture in chapter_re.captures_iter(html) {
            let entry_url = decode_html(&capture[1]);
            let chapter_id = capture[3].to_string();
            if !seen.insert(chapter_id.clone()) {
                continue;
            }
            if !is_hanime_url_for_work(&entry_url, work_id) {
                parse_errors.push(format!(
                    "ignored chapter entry outside HanimeOne work: {entry_url}"
                ));
                continue;
            }
            let Some(asset_url) = normalize_asset_locator(&capture[4]) else {
                parse_errors.push(format!(
                    "ignored chapter {chapter_id} with non-HTTP(S) asset locator"
                ));
                continue;
            };
            let page = Page {
                page_id: format!("{work_id}:{chapter_id}:1"),
                ordinal: 1,
                entry_url: entry_url.clone(),
                assets: vec![Asset {
                    asset_id: format!("{work_id}:{chapter_id}:asset"),
                    kind: AssetKind::Image,
                    locator: asset_url,
                    media_type: Some("image/jpeg".into()),
                    provenance: provenance(),
                }],
                provenance: provenance(),
            };
            chapters.push(Chapter {
                chapter_id,
                ordinal: capture[3].parse().ok(),
                title: None,
                entry_url,
                pages: vec![page],
                provenance: provenance(),
            });
        }
        chapters.sort_by_key(|chapter| chapter.ordinal.unwrap_or(u32::MAX));
        let cover = extract_meta_property(html, "og:image").and_then(|locator| {
            let Some(locator) = normalize_asset_locator(&locator) else {
                parse_errors.push("ignored cover with non-HTTP(S) asset locator".into());
                return None;
            };
            Some(Asset {
                asset_id: format!("{work_id}:cover"),
                kind: AssetKind::Cover,
                locator,
                media_type: Some("image/jpeg".into()),
                provenance: provenance(),
            })
        });
        let work = Work {
            work_id: format!("hanimeone:{work_id}"),
            title: title.clone(),
            metadata: metadata.clone(),
            provenance: provenance(),
        };
        let edition = Edition {
            edition_id: format!("hanimeone:{work_id}:default"),
            work_id: work.work_id.clone(),
            label: Some("HanimeOne page listing".into()),
            language: None,
            chapters,
            cover,
            metadata,
            provenance: provenance(),
        };
        let chapter_count = edition.chapters.len();
        let status = if chapter_count == 0 {
            if parse_errors.is_empty() {
                ProbeStatus::NotFound
            } else {
                ProbeStatus::Partial
            }
        } else if !parse_errors.is_empty() {
            ProbeStatus::Partial
        } else {
            ProbeStatus::Succeeded
        };
        let mut report = ProbeReport::empty(self.id(), status);
        report.work = Some(work);
        report.edition = Some(edition);
        report.capabilities_used = self
            .capabilities()
            .into_iter()
            .map(|cap| format!("{cap:?}"))
            .collect();
        report.evidence = vec![crate::report::ProbeEvidence {
            kind: if policy.network_allowed {
                EvidenceKind::SourceResponse
            } else {
                EvidenceKind::OfflineFixture
            },
            reference: if policy.network_allowed {
                "hanimeone-public-html".into()
            } else {
                "fixtures/hanimeone/11973.html".into()
            },
            fields_supported: vec![
                "work_id".into(),
                "title".into(),
                "rating".into(),
                "rating_provenance".into(),
                "chapter_entry_urls".into(),
                "asset_locators".into(),
            ],
        }];
        report
            .limitations
            .push("Read-only metadata probe. No image bytes were requested or downloaded.".into());
        report.limitations.push("Each visible /comic/{id}/{n} entry is modeled as a chapter with one image locator. The viewer's inner page count is not verified.".into());
        if !policy.credentials_allowed {
            report
                .limitations
                .push("Credentials and cookies were disabled by policy.".into());
        }
        if chapter_count == 0 {
            report.errors.push(
                "No chapter/image entry matched the known HanimeOne listing structure.".into(),
            );
        }
        report.errors.extend(parse_errors);
        Ok(report)
    }
}

fn extract_id(url: &str) -> Option<&str> {
    Regex::new(r"/comic/(\d+)")
        .ok()?
        .captures(url)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
}

fn is_hanime_url_for_work(url: &str, work_id: &str) -> bool {
    matches_url(url)
        && extract_id(url)
            .map(|candidate| candidate == work_id)
            .unwrap_or(false)
}

fn matches_url(url: &str) -> bool {
    Regex::new(r"^https://(?:www\.)?hanimeone\.me/comic/\d+(?:/\d+)?/?(?:\?.*)?$")
        .expect("constant URL regex")
        .is_match(url)
}

fn normalize_asset_locator(value: &str) -> Option<String> {
    let candidate = decode_html(value)
        .split(',')
        .next()?
        .split_whitespace()
        .next()?
        .to_string();
    if Regex::new(r#"^https?://[^\s<>"']+$"#)
        .expect("constant asset URL regex")
        .is_match(&candidate)
    {
        Some(candidate)
    } else {
        None
    }
}

fn extract_meta(html: &str, relation: &str) -> Option<String> {
    let pattern = format!(
        r#"<link[^>]*rel="{}"[^>]*href="([^"]+)""#,
        regex::escape(relation)
    );
    capture_first(html, &pattern).map(|s| decode_html(&s))
}

fn extract_meta_property(html: &str, property: &str) -> Option<String> {
    let pattern = format!(
        r#"<meta[^>]*property="{}"[^>]*content="([^"]*)""#,
        regex::escape(property)
    );
    capture_first(html, &pattern).map(|s| decode_html(&s))
}

fn extract_meta_name(html: &str, name: &str) -> Option<String> {
    let pattern = format!(
        r#"<meta[^>]*name="{}"[^>]*content="([^"]*)""#,
        regex::escape(name)
    );
    capture_first(html, &pattern).map(|s| decode_html(&s))
}

fn extract_text(html: &str, pattern: &str) -> Option<String> {
    capture_first(html, pattern)
        .map(|s| decode_html(&strip_tags(&s)).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn capture_first(html: &str, pattern: &str) -> Option<String> {
    Regex::new(pattern)
        .ok()?
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn strip_tags(value: &str) -> String {
    Regex::new(r"<[^>]+>")
        .expect("constant tag regex")
        .replace_all(value, "")
        .to_string()
}

pub(crate) fn decode_html(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_offline_fixture_without_network() {
        let html = fs::read_to_string("../../fixtures/hanimeone/11973.html").unwrap();
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973",
                &html,
                &FetchPolicy::offline(),
            )
            .unwrap();
        assert_eq!(report.status, ProbeStatus::Succeeded);
        let edition = report.edition.unwrap();
        assert_eq!(edition.chapters.len(), 2);
        assert_eq!(edition.chapters[0].chapter_id, "1");
        assert_eq!(
            edition.chapters[1].pages[0].assets[0].locator,
            "https://cdn.invalid/11973/2.jpg"
        );
    }

    #[test]
    fn rejects_untrusted_chapter_and_asset_locators() {
        let html = r#"
            <link rel="canonical" href="https://evil.example/redirect">
            <a href="javascript:alert(1)/comic/777/2"><img data-srcset="javascript:alert(2), https://cdn.evil/x.jpg 2x"></a>
            <a href="https://other.example/comic/11973/1"><img data-src="file:///etc/passwd"></a>
        "#;
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973",
                html,
                &FetchPolicy::offline(),
            )
            .unwrap();
        assert_eq!(report.status, ProbeStatus::Partial);
        assert!(report.edition.unwrap().chapters.is_empty());
        assert!(report
            .errors
            .iter()
            .any(|error| error.contains("outside HanimeOne")));
    }

    #[test]
    fn malformed_html_is_a_structured_not_found_or_partial_result() {
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973",
                "<html><meta property=\"og:title\" content=\"unterminated",
                &FetchPolicy::offline(),
            )
            .unwrap();
        assert!(matches!(
            report.status,
            ProbeStatus::NotFound | ProbeStatus::Partial
        ));
        assert_eq!(report.contract_version, "find-book.adapter.v1");
    }
}
