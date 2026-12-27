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
            AdapterCapability::Search,
            AdapterCapability::Download,
            AdapterCapability::Export,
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
        let mut authors = extract_artists(html);
        if authors.is_empty() {
            if let Some(author) = extract_meta_name(html, "author") {
                if !author.eq_ignore_ascii_case("hanime1") {
                    authors.push(author);
                }
            }
        }
        let mut metadata = Metadata {
            title: title.clone(),
            authors,
            ..Metadata::default()
        };
        if let Some(ref value) = rating {
            metadata.fields.insert("rating".into(), value.clone());
        }
        if let Some(value) = age_declaration {
            metadata.fields.insert("age_declaration".into(), value);
        }
        if rating
            .as_deref()
            .is_some_and(|value| value.eq_ignore_ascii_case("adult"))
            && !metadata.fields.contains_key("age_declaration")
        {
            metadata.fields.insert(
                "age_declaration".into(),
                "explicit site rating=adult".into(),
            );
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
        if let Some(chapter_no) = extract_chapter_id(source_url) {
            let asset_locators = extract_meta_attribute(html, "current-page-image", "src")
                .or_else(|| extract_meta_attribute(html, "current-page-image", "data-src"))
                .and_then(|value| normalized_asset_locators(&value));
            let has_locator = asset_locators.is_some();
            let mut report = ProbeReport::empty(
                self.id(),
                if has_locator {
                    ProbeStatus::Succeeded
                } else {
                    ProbeStatus::Partial
                },
            );
            let page = asset_locators.map(|(locator, fallback_locator)| Page {
                page_id: format!("{work_id}:{chapter_no}:1"),
                ordinal: 1,
                entry_url: source_url.into(),
                assets: vec![Asset {
                    asset_id: format!("{work_id}:{chapter_no}:asset"),
                    kind: AssetKind::Image,
                    locator,
                    fallback_locator,
                    media_type: Some("image/jpeg".into()),
                    provenance: provenance(),
                }],
                provenance: provenance(),
            });
            let chapter = Chapter {
                chapter_id: chapter_no.to_string(),
                ordinal: Some(chapter_no),
                title: title.clone(),
                entry_url: source_url.into(),
                pages: page.into_iter().collect(),
                provenance: provenance(),
            };
            let work = Work {
                work_id: format!("hanimeone:{work_id}"),
                title: title.clone(),
                metadata: metadata.clone(),
                provenance: provenance(),
            };
            let edition = Edition {
                edition_id: format!("hanimeone:{work_id}:default"),
                work_id: work.work_id.clone(),
                label: Some("HanimeOne chapter page".into()),
                language: None,
                chapters: vec![chapter],
                cover: None,
                metadata,
                provenance: provenance(),
            };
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
                    "hanimeone-public-chapter-html".into()
                } else {
                    "fixtures/hanimeone/11973.html".into()
                },
                fields_supported: vec![
                    "work_id".into(),
                    "title".into(),
                    "author".into(),
                    "rating".into(),
                    "asset_locator".into(),
                ],
            }];
            if !has_locator {
                report.errors.push(
                    "Chapter page did not expose a static current-page-image locator.".into(),
                );
            }
            return Ok(report);
        }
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
            let Some((asset_url, fallback_locator)) = normalized_asset_locators(&capture[4]) else {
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
                    fallback_locator,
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
            let Some((locator, fallback_locator)) = normalized_asset_locators(&locator) else {
                parse_errors.push("ignored cover with non-HTTP(S) asset locator".into());
                return None;
            };
            Some(Asset {
                asset_id: format!("{work_id}:cover"),
                kind: AssetKind::Cover,
                locator,
                fallback_locator,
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

fn extract_chapter_id(url: &str) -> Option<u32> {
    Regex::new(r"/comic/\d+/(\d+)(?:[/?#]|$)")
        .ok()?
        .captures(url)
        .and_then(|capture| capture.get(1))
        .and_then(|value| value.as_str().parse().ok())
}

fn is_hanime_url_for_work(url: &str, work_id: &str) -> bool {
    matches_url(url)
        && extract_id(url)
            .map(|candidate| candidate == work_id)
            .unwrap_or(false)
}

fn matches_url(url: &str) -> bool {
    Regex::new(r"^https://hanimeone\.me/comic/\d+(?:/\d+)?/?(?:\?.*)?(?:#.*)?$")
        .expect("constant URL regex")
        .is_match(url)
}

fn extract_meta_attribute(html: &str, id: &str, attribute: &str) -> Option<String> {
    let pattern = format!(
        r#"<img[^>]*id="{}"[^>]*{}="([^"]+)""#,
        regex::escape(id),
        regex::escape(attribute)
    );
    capture_first(html, &pattern).map(|value| decode_html(&value))
}

fn extract_artists(html: &str) -> Vec<String> {
    let pattern =
        Regex::new(r#"href="https://hanimeone\.me/artists/[^\"]+"[^>]*>\s*<div[^>]*>(.*?)</div>"#)
            .expect("constant artist regex");
    let mut artists = Vec::new();
    for capture in pattern.captures_iter(html) {
        let artist = decode_html(&strip_tags(
            capture.get(1).map(|m| m.as_str()).unwrap_or(""),
        ))
        .trim()
        .to_string();
        if !artist.is_empty() && !artists.contains(&artist) {
            artists.push(artist);
        }
    }
    artists
}

fn normalized_asset_locators(value: &str) -> Option<(String, Option<String>)> {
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
        let locator = normalize_nhentai_thumbnail(&candidate);
        let fallback_locator = (locator != candidate).then_some(candidate);
        Some((locator, fallback_locator))
    } else {
        None
    }
}

fn normalize_nhentai_thumbnail(candidate: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(candidate) else {
        return candidate.to_string();
    };
    if url.scheme() != "https"
        || url.host_str() != Some("t2.nhentai.net")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return candidate.to_string();
    }
    let Some(capture) = Regex::new(r"^/galleries/(\d+)/(\d+)t\.(?:webp|jpg)$")
        .expect("constant nhentai thumbnail regex")
        .captures(url.path())
    else {
        return candidate.to_string();
    };
    let gallery_id = capture
        .get(1)
        .expect("gallery id capture")
        .as_str()
        .to_string();
    let page_number = capture
        .get(2)
        .expect("page number capture")
        .as_str()
        .to_string();
    url.set_host(Some("i2.nhentai.net"))
        .expect("constant nhentai image host");
    url.set_path(&format!("/galleries/{gallery_id}/{page_number}.jpg"));
    url.to_string()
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
        assert_eq!(
            edition.chapters[1].pages[0].assets[0].fallback_locator,
            None
        );
    }

    #[test]
    fn preserves_matching_thumbnail_fallbacks_for_chapter_list_and_cover() {
        let listing_html = r#"
            <meta property="og:title" content="fixture">
            <meta property="og:image" content="https://t2.nhentai.net/galleries/3242257/218t.webp">
            <a href="https://hanimeone.me/comic/11973/1"><img data-src="https://t2.nhentai.net/galleries/3242257/218t.webp"></a>
            <a href="https://hanimeone.me/comic/11973/2"><img data-src="https://t2.nhentai.net/galleries/3242257/219t.png"></a>
        "#;
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973",
                listing_html,
                &FetchPolicy::offline(),
            )
            .unwrap();
        let edition = report.edition.unwrap();
        let matching_asset = &edition.chapters[0].pages[0].assets[0];
        assert_eq!(
            matching_asset.locator,
            "https://i2.nhentai.net/galleries/3242257/218.jpg"
        );
        assert_eq!(
            matching_asset.fallback_locator.as_deref(),
            Some("https://t2.nhentai.net/galleries/3242257/218t.webp")
        );
        let non_matching_asset = &edition.chapters[1].pages[0].assets[0];
        assert_eq!(
            non_matching_asset.locator,
            "https://t2.nhentai.net/galleries/3242257/219t.png"
        );
        assert_eq!(non_matching_asset.fallback_locator, None);
        let cover = edition.cover.as_ref().unwrap();
        assert_eq!(
            cover.locator,
            "https://i2.nhentai.net/galleries/3242257/218.jpg"
        );
        assert_eq!(
            cover.fallback_locator.as_deref(),
            Some("https://t2.nhentai.net/galleries/3242257/218t.webp")
        );

        let pages = crate::download::pages_from_edition(&edition);
        assert_eq!(
            pages[0].fallback_locator.as_deref(),
            Some("https://t2.nhentai.net/galleries/3242257/218t.webp")
        );
    }

    #[test]
    fn preserves_matching_thumbnail_fallback_on_chapter_page() {
        let chapter_html = r#"
            <meta name="rating" content="adult">
            <img id="current-page-image" src="https://t2.nhentai.net/galleries/3242257/218t.webp">
        "#;
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973/1",
                chapter_html,
                &FetchPolicy::offline(),
            )
            .unwrap();
        let asset = &report.edition.unwrap().chapters[0].pages[0].assets[0];
        assert_eq!(
            asset.locator,
            "https://i2.nhentai.net/galleries/3242257/218.jpg"
        );
        assert_eq!(
            asset.fallback_locator.as_deref(),
            Some("https://t2.nhentai.net/galleries/3242257/218t.webp")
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

    #[test]
    fn adult_rating_is_preserved_as_an_explicit_age_boundary() {
        let report = HanimeOneAdapter
            .probe_html(
                "https://hanimeone.me/comic/11973",
                r#"<meta name="rating" content="adult"><meta property="og:title" content="x"><a href="https://hanimeone.me/comic/11973/1"><img data-src="https://cdn.invalid/x.jpg"></a>"#,
                &FetchPolicy::offline(),
            )
            .unwrap();
        assert_eq!(
            report
                .edition
                .unwrap()
                .metadata
                .fields
                .get("age_declaration")
                .map(String::as_str),
            Some("explicit site rating=adult")
        );
    }

    #[test]
    fn only_canonical_hanime_host_is_accepted() {
        assert!(HanimeOneAdapter.matches_url("https://hanimeone.me/comic/11973"));
        assert!(!HanimeOneAdapter.matches_url("https://www.hanimeone.me/comic/11973"));
        assert!(!HanimeOneAdapter.matches_url("http://hanimeone.me/comic/11973"));
    }

    #[test]
    fn normalizes_confirmed_nhentai_thumbnail_locators() {
        assert_eq!(
            normalized_asset_locators("https://t2.nhentai.net/galleries/3242257/218t.webp"),
            Some((
                "https://i2.nhentai.net/galleries/3242257/218.jpg".into(),
                Some("https://t2.nhentai.net/galleries/3242257/218t.webp".into())
            ))
        );
        assert_eq!(
            normalized_asset_locators("https://t2.nhentai.net/galleries/1776253/10t.jpg"),
            Some((
                "https://i2.nhentai.net/galleries/1776253/10.jpg".into(),
                Some("https://t2.nhentai.net/galleries/1776253/10t.jpg".into())
            ))
        );
    }

    #[test]
    fn preserves_non_matching_nhentai_and_other_locators() {
        for locator in [
            "https://i2.nhentai.net/galleries/3242257/218.jpg",
            "https://t1.nhentai.net/galleries/3242257/218t.webp",
            "https://t2.nhentai.net/galleries/3242257/218.webp",
            "https://t2.nhentai.net/galleries/3242257/218t.png",
            "https://t2.nhentai.net/galleries/3242257/218t.webp?size=small",
            "https://cdn.invalid/11973/2.jpg",
        ] {
            assert_eq!(
                normalized_asset_locators(locator),
                Some((locator.into(), None))
            );
        }
    }
}
