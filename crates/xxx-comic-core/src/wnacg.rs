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
use scraper::{Html, Selector};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "wnacg",
    official_hosts: &["www.wnacg.com", "wnacg.com", "www.wn07.ru"],
    candidate_hosts: &[],
    work_pattern: r"^https://(?:(?:www\.)?wnacg\.com|www\.wn07\.ru)/(?:photos-(?:index|gallery)-aid-|comic/)(?P<id>\d+)(?:\.html)?(?:[/?#]|$)",
    chapter_pattern: r"^https://(?:(?:www\.)?wnacg\.com|www\.wn07\.ru)/photos-index-aid-(?P<work>\d+)-cid-(?P<chapter>\d+)(?:\.html)?(?:[/?#]|$)",
    fixture_url: "https://www.wnacg.com/photos-index-aid-12345.html",
    reason: "Album index and gallery imglist with site Referer.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct WnacgAdapter;

impl WnacgAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for WnacgAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for WnacgAdapter {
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
    api_hosts: DEFINITION.official_hosts,
    image_hosts: &["qy0.ru", "wnimg.ru"],
    image_headers: |source| referer(root(source)),
    concurrency: 10,
    delay_ms: 1000,
    credential: None,
    resolve,
};
fn root(source: &str) -> &'static str {
    if source.starts_with("https://www.wn07.ru/") {
        "https://www.wn07.ru/"
    } else {
        "https://www.wnacg.com/"
    }
}
fn resolve(session: &mut Session, id: &str) -> Result<Book, String> {
    let base = root(&session.source);
    let headers = referer(base);
    let html = session.request(&format!("{base}photos-index-aid-{id}.html"), &headers, None)?;
    let doc = Html::parse_document(&html);
    let title = doc
        .select(&Selector::parse("#bodywrap > h2").unwrap())
        .next()
        .ok_or("Missing album title")?
        .text()
        .collect::<String>()
        .trim()
        .to_owned();
    let tags = doc
        .select(&Selector::parse(".tagshow").unwrap())
        .map(|e| e.text().collect::<String>().trim().to_owned())
        .collect();
    let count = doc
        .select(&Selector::parse(".asTBcell.uwconn > label").unwrap())
        .nth(1)
        .and_then(|e| e.text().next())
        .and_then(|s| s.trim().strip_prefix("頁數："))
        .and_then(|s| s.strip_suffix('P'))
        .and_then(|s| s.parse::<usize>().ok());
    let mut entry = Entry::new(id, &title, format!("{base}photos-gallery-aid-{id}.html"));
    let mut metadata = Metadata {
        title: Some(title),
        tags,
        ..Default::default()
    };
    if let Some(n) = count {
        metadata.fields.insert("page_count".into(), n.to_string());
    }
    if session.limit.is_some() {
        entry.images = parse_list(&session.request(&entry.url, &headers, None)?)?;
        if count.is_some_and(|n| n != entry.images.len()) {
            return Err("Gallery page count differs from album metadata".into());
        }
    }
    Ok(Book {
        metadata,
        chapters: vec![entry],
    })
}
fn parse_list(html: &str) -> Result<Vec<String>, String> {
    let line = html
        .lines()
        .find_map(|s| s.split_once("var imglist = ").map(|(_, tail)| tail))
        .ok_or("Gallery imglist missing")?;
    let list = line
        .get(
            line.find('[').ok_or("Missing imglist start")?
                ..=line.rfind(']').ok_or("Missing imglist end")?,
        )
        .ok_or("Invalid imglist")?;
    let json = list
        .replace("url:", r#""url":"#)
        .replace("caption:", r#""caption":"#)
        .replace("fast_img_host+", "")
        .replace("\\\"", "\"");
    #[derive(serde::Deserialize)]
    struct Item {
        url: String,
    }
    let items: Vec<Item> = serde_json::from_str(&json).map_err(|_| "Invalid gallery imglist")?;
    items
        .into_iter()
        .filter(|item| !item.url.ends_with("shoucang.jpg"))
        .map(|item| {
            if !item.url.starts_with("//") {
                return Err("Invalid gallery image URL".into());
            }
            Ok(format!("https:{}", item.url))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_strips_favorite_card_and_preserves_query_in_memory() {
        let text = r#"document.writeln("var imglist = [{url: fast_img_host+\"//img1.qy0.ru/a.jpg?verify=sample\", caption: \"[01]\"},{url: fast_img_host+\"/images/shoucang.jpg\", caption: \"favorite\"}];");"#;
        let urls = parse_list(text).unwrap();
        assert_eq!(urls, ["https://img1.qy0.ru/a.jpg?verify=sample"]);
        assert_eq!(
            crate::download::public_locator(&urls[0]),
            "https://img1.qy0.ru/a.jpg"
        );
        assert!(parse_list("var imglist = [{url:alert(1)}]").is_err());
    }
}
