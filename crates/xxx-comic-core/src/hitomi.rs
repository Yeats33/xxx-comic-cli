use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};
use crate::{
    live::{referer, Book, Entry, LiveSite, Session},
    model::Metadata,
};
use regex::Regex;
use reqwest::header::HeaderMap;
use std::collections::HashSet;

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "hitomi",
    official_hosts: &["hitomi.la"],
    candidate_hosts: &["ltn.hitomi.la", "n.hitomi.la"],
    work_pattern: r"^https://hitomi\.la/(?:galleries/(?P<id>\d+)|(?:doujinshi|manga|artistcg|gamecg|imageset|cg)/[^/?#]+-(?P<slug_id>\d+))\.html(?:[?#]|$)",
    chapter_pattern: r"^https://hitomi\.la/(?:galleries/(?P<work>\d+)|(?:doujinshi|manga|artistcg|gamecg|imageset|cg)/[^/?#]+-(?P<slug_work>\d+))\.html(?:[?#]|$)",
    fixture_url: "https://hitomi.la/galleries/12345.html",
    reason: "Gallery metadata and gg.js WebP routing.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct HitomiAdapter;

impl HitomiAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for HitomiAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for HitomiAdapter {
    fn id(&self) -> &'static str {
        self.adapter().id()
    }
    fn matches_url(&self, url: &str) -> bool {
        self.adapter().matches_url(url)
    }
    fn capabilities(&self) -> Vec<AdapterCapability> {
        crate::live::capabilities()
    }
    fn live_site(&self) -> Option<&'static crate::live::LiveSite> {
        Some(&LIVE)
    }
    fn probe_html(
        &self,
        source_url: &str,
        html: &str,
        policy: &FetchPolicy,
    ) -> Result<ProbeReport, AdapterError> {
        self.adapter().probe_html(source_url, html, policy)
    }
}

static LIVE: LiveSite = LiveSite {
    definition: DEFINITION,
    api_host_env: None,
    image_host_env: None,
    api_hosts: &["ltn.gold-usergeneratedcontent.net"],
    image_hosts: &[
        "w1.gold-usergeneratedcontent.net",
        "w2.gold-usergeneratedcontent.net",
    ],
    image_headers: |_| referer("https://hitomi.la/"),
    concurrency: 4,
    delay_ms: 0,
    credential: None,
    resolve,
};
const CDN: &str = "https://ltn.gold-usergeneratedcontent.net";
#[derive(serde::Deserialize)]
struct Gallery {
    id: serde_json::Value,
    title: String,
    language: Option<String>,
    files: Vec<File>,
    artists: Option<Vec<Artist>>,
    tags: Option<Vec<Tag>>,
}
#[derive(serde::Deserialize)]
struct Artist {
    artist: String,
}
#[derive(serde::Deserialize)]
struct Tag {
    tag: String,
}
#[derive(serde::Deserialize)]
struct File {
    hash: String,
}
fn parse_gallery(text: &str, id: &str) -> Result<Gallery, String> {
    let json = text
        .trim()
        .strip_prefix("var galleryinfo = ")
        .ok_or("Missing galleryinfo")?
        .trim_end_matches(';');
    let gallery: Gallery = serde_json::from_str(json).map_err(|_| "Invalid galleryinfo JSON")?;
    if (gallery.id.as_str() != Some(id)
        && gallery.id.as_u64().map(|n| n.to_string()).as_deref() != Some(id))
        || gallery.files.is_empty()
    {
        return Err("Gallery identity mismatch or missing pages".into());
    }
    Ok(gallery)
}
fn resolve(session: &mut Session, id: &str) -> Result<Book, String> {
    let headers = HeaderMap::new();
    let gallery = parse_gallery(
        &session.request(&format!("{CDN}/galleries/{id}.js"), &headers, None)?,
        id,
    )?;
    let mut entry = Entry::new(
        id,
        &gallery.title,
        format!("https://hitomi.la/galleries/{id}.html"),
    );
    let mut metadata = Metadata {
        title: Some(gallery.title),
        language: gallery.language,
        authors: gallery
            .artists
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.artist)
            .collect(),
        tags: gallery
            .tags
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.tag)
            .collect(),
        ..Default::default()
    };
    metadata
        .fields
        .insert("page_count".into(), gallery.files.len().to_string());
    if let Some(limit) = session.limit {
        let routing = Routing::parse(&session.request(&format!("{CDN}/gg.js"), &headers, None)?)?;
        entry.images = gallery
            .files
            .iter()
            .take(limit)
            .map(|f| routing.webp(&f.hash))
            .collect::<Result<_, _>>()?;
    }
    Ok(Book {
        metadata,
        chapters: vec![entry],
    })
}
struct Routing {
    base: String,
    default: u8,
    alternate: u8,
    cases: HashSet<u16>,
}
impl Routing {
    fn parse(gg: &str) -> Result<Self, String> {
        let capture = |pattern: &str| {
            Regex::new(pattern)
                .unwrap()
                .captures(gg)
                .map(|m| m[1].to_string())
                .ok_or("Invalid gg.js routing data")
        };
        let default = capture(r"var o = ([01])")?.parse().unwrap();
        let alternate = capture(r"o = ([01]); break;")?.parse().unwrap();
        let base = capture(r"b: '([0-9]+/)'")?;
        let cases = Regex::new(r"case (\d+):")
            .unwrap()
            .captures_iter(gg)
            .map(|m| m[1].parse().map_err(|_| "Invalid gg.js case"))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            base,
            default,
            alternate,
            cases,
        })
    }
    fn webp(&self, hash: &str) -> Result<String, String> {
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Invalid gallery hash".into());
        }
        let key = u16::from_str_radix(&format!("{}{}", &hash[63..], &hash[61..63]), 16).unwrap();
        let shard = 1 + if self.cases.contains(&key) {
            self.alternate
        } else {
            self.default
        };
        let base = self.base.trim_end_matches('/');
        Ok(format!(
            "https://w{shard}.gold-usergeneratedcontent.net/{base}/{key}/{hash}.webp"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_identity_and_webp_shards() {
        let hash = format!("{}abc", "0".repeat(61));
        let js = format!(
            r#"var galleryinfo = {{"id":"42","title":"sample","files":[{{"hash":"{hash}"}}]}};"#
        );
        assert!(parse_gallery(&js, "41").is_err());
        let gallery = parse_gallery(&js, "42").unwrap();
        let routing = Routing::parse("var o = 0; case 3243: o = 1; break; b: '123/'").unwrap();
        assert_eq!(
            routing.webp(&gallery.files[0].hash).unwrap(),
            format!("https://w2.gold-usergeneratedcontent.net/123/3243/{hash}.webp")
        );
        assert!(routing
            .webp(&"0".repeat(64))
            .unwrap()
            .starts_with("https://w1."));
        assert!(routing.webp("bad").is_err());
        assert!(Routing::parse("alert(1)").is_err());
    }
}
