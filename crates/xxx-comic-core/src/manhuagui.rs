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
use scraper::{Html, Selector};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "manhuagui",
    official_hosts: &["www.manhuagui.com", "manhuagui.com"],
    candidate_hosts: &[],
    work_pattern: r"^https://(?:www\.)?manhuagui\.com/comic/(?P<id>[A-Za-z0-9_-]+)(?:/|[?#]|$)",
    chapter_pattern: r"^https://(?:www\.)?manhuagui\.com/comic/(?P<work>[A-Za-z0-9_-]+)/(?P<chapter>[A-Za-z0-9_-]+)\.html(?:[?#]|$)",
    fixture_url: "https://www.manhuagui.com/comic/12345/",
    reason: "The public Manhuagui endpoint is unreachable. Retry later and do not bypass access controls.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct ManhuaguiAdapter;

impl ManhuaguiAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for ManhuaguiAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for ManhuaguiAdapter {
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
    api_hosts: &["www.manhuagui.com"],
    image_hosts: &["i.hamreus.com"],
    image_headers: |_| referer("https://www.manhuagui.com/"),
    concurrency: 10,
    delay_ms: 0,
    credential: None,
    resolve,
};

fn resolve(session: &mut Session, id: &str) -> Result<Book, String> {
    id.parse::<u64>()
        .map_err(|_| "Expected numeric Manhuagui work ID")?;
    let html = session.request(
        &format!("https://www.manhuagui.com/comic/{id}/"),
        &HeaderMap::new(),
        None,
    )?;
    let mut book = parse_book(id, &html)?;
    if session.limit.is_some() {
        let chapter = session.select(&mut book.chapters)?;
        let html = session.request(&chapter.url, &HeaderMap::new(), None)?;
        chapter.images = parse_images(&html, id, &chapter.id)?;
    }
    Ok(book)
}

fn unpack(data: &str) -> Result<String, String> {
    if data.len() > 128 * 1024 {
        return Err("Oversized LZ-String data".into());
    }
    let units = lz_str::decompress_from_base64(data).ok_or("Invalid LZ-String data")?;
    String::from_utf16(&units).map_err(|_| "Invalid LZ-String text".into())
}
fn parse_book(id: &str, html: &str) -> Result<Book, String> {
    let doc = Html::parse_document(html);
    let text = |css: &str| {
        doc.select(&Selector::parse(css).unwrap())
            .next()
            .map(|e| e.text().collect::<String>().trim().to_owned())
    };
    let metadata = Metadata {
        title: text(".book-title h1"),
        description: text("#intro-cut"),
        ..Default::default()
    };
    let fragment = doc
        .select(&Selector::parse("#__VIEWSTATE").unwrap())
        .next()
        .and_then(|e| e.attr("value"))
        .map(unpack)
        .transpose()?
        .map(|s| Html::parse_fragment(&s));
    let mut chapters = vec![];
    let links = Selector::parse("li a[href]").unwrap();
    for ul in fragment
        .as_ref()
        .unwrap_or(&doc)
        .select(&Selector::parse(".chapter-list ul").unwrap())
    {
        for a in ul.select(&links).collect::<Vec<_>>().into_iter().rev() {
            let path = a.attr("href").unwrap();
            let cid = path
                .strip_prefix(&format!("/comic/{id}/"))
                .and_then(|s| s.strip_suffix(".html"))
                .ok_or("Invalid chapter path")?;
            cid.parse::<u64>().map_err(|_| "Invalid chapter ID")?;
            chapters.push(Entry::new(
                cid,
                a.attr("title").unwrap_or(cid),
                format!("https://www.manhuagui.com{path}"),
            ));
        }
    }
    Ok(Book { metadata, chapters })
}

// The packed call contains a radix, a word count and an LZ-String dictionary.
// Replace individual tokens once. Never evaluate the JavaScript wrapper.
fn parse_images(html: &str, id: &str, chapter: &str) -> Result<Vec<String>, String> {
    let pattern = Regex::new(r"\}\('(.*?)',(\d+),(\d+),'([A-Za-z0-9+/=]+)'").unwrap();
    let m = pattern.captures(html).ok_or("Chapter payload missing")?;
    let radix = m[2]
        .parse::<usize>()
        .ok()
        .filter(|n| (2..=62).contains(n))
        .ok_or("Invalid dictionary radix")?;
    let count = m[3]
        .parse::<usize>()
        .map_err(|_| "Invalid dictionary size")?;
    let dict = unpack(&m[4])?;
    let words: Vec<_> = dict.split('|').collect();
    if count > words.len() {
        return Err("Truncated chapter dictionary".into());
    }
    let tokens = Regex::new(r"(?-u:\b\w+\b)").unwrap();
    let input = &m[1];
    let mut result = String::new();
    let mut last = 0;
    for token in tokens.find_iter(input) {
        result.push_str(&input[last..token.start()]);
        let n = token.as_str().bytes().try_fold(0usize, |n, ch| {
            let digit = match ch {
                b'0'..=b'9' => ch - b'0',
                b'a'..=b'z' => ch - b'a' + 10,
                b'A'..=b'Z' => ch - b'A' + 36,
                _ => return None,
            } as usize;
            if digit >= radix {
                return None;
            }
            n.checked_mul(radix)?.checked_add(digit)
        });
        let replacement = n
            .filter(|&n| n < count)
            .map(|n| words[n])
            .filter(|s| !s.is_empty())
            .unwrap_or(token.as_str());
        result.push_str(replacement);
        if result.len() > 4 * 1024 * 1024 {
            return Err("Chapter payload exceeds limit".into());
        }
        last = token.end();
    }
    result.push_str(&input[last..]);
    let start = result.find("({").ok_or("Chapter JSON missing")? + 1;
    let end = result.rfind("})").ok_or("Chapter JSON incomplete")? + 1;
    #[derive(serde::Deserialize)]
    struct Payload {
        bid: u64,
        cid: u64,
        path: String,
        files: Vec<String>,
        len: usize,
        sl: Option<Signature>,
    }
    #[derive(serde::Deserialize)]
    struct Signature {
        e: u64,
        m: String,
    }
    let data: Payload = serde_json::from_str(result.get(start..end).ok_or("Bad chapter JSON")?)
        .map_err(|_| "Invalid chapter JSON")?;
    if data.bid.to_string() != id
        || data.cid.to_string() != chapter
        || data.len != data.files.len()
        || !data.path.starts_with('/')
    {
        return Err("Chapter identity, path or page count mismatch".into());
    }
    // Upstream PR #54 forwards the server's expiring query intact. Never log it.
    let query = if let Some(sl) = data.sl {
        format!(
            "?{}",
            reqwest::Url::parse_with_params(
                "https://i.hamreus.com/",
                [("e", sl.e.to_string()), ("m", sl.m)]
            )
            .unwrap()
            .query()
            .unwrap()
        )
    } else {
        String::new()
    };
    Ok(data
        .files
        .into_iter()
        .map(|f| {
            format!(
                "https://i.hamreus.com{}{}{query}",
                data.path,
                f.trim_end_matches(".webp")
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unreachable_public_endpoint_recommends_retry_without_bypass() {
        assert!(DEFINITION.reason.contains("unreachable"));
        assert!(DEFINITION.reason.contains("Retry later"));
        assert!(DEFINITION.reason.contains("do not bypass access controls"));
    }

    #[test]
    fn viewstate_and_visible_lists_use_same_order() {
        let list = r#"<div class="chapter-list"><ul><li><a href="/comic/7/9.html" title="two"></a></li><li><a href="/comic/7/8.html" title="one"></a></li></ul></div>"#;
        let compressed = lz_str::compress_to_base64(list);
        let hidden = format!(r#"<input id="__VIEWSTATE" value="{compressed}">"#);
        for html in [list, &hidden] {
            let book = parse_book("7", html).unwrap();
            assert_eq!(book.chapters[0].id, "8");
            assert_eq!(book.chapters[1].title, "two");
        }
    }
    #[test]
    fn static_dictionary_and_expiring_query() {
        let dict = lz_str::compress_to_base64("bid|cid|files|path|len|1");
        let payload =
            r#"f({"0":7,"1":8,"2":["image.jpg.webp"],"3":"/dir/","4":5,"sl":{"e":123,"m":"a+b"}})"#;
        let html = format!("}}('{payload}',62,6,'{dict}')");
        assert_eq!(
            parse_images(&html, "7", "8").unwrap(),
            ["https://i.hamreus.com/dir/image.jpg?e=123&m=a%2Bb"]
        );
        assert!(parse_images(&html, "7", "9").is_err());
        assert!(parse_images(&html.replace(",62,6,", ",1,6,"), "7", "8").is_err());
    }
}
