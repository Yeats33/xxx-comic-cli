use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};
use crate::{
    live::{referer, secret, Book, Entry, LiveSite, Session},
    model::Metadata,
};
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{json, Value};

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "bilibili-manga",
    official_hosts: &["manga.bilibili.com"],
    candidate_hosts: &["www.bilibili.com"],
    work_pattern: r"^https://(?:manga\.)?bilibili\.com/(?:detail/)?(?P<id>mc\d+|\d+)(?:[/?#]|$)",
    chapter_pattern: r"^https://(?:manga\.)?bilibili\.com/(?:detail/)?(?P<work>mc\d+|\d+)/(?:chapter/)?(?P<chapter>[A-Za-z0-9_-]+)(?:[/?#]|$)",
    fixture_url: "https://manga.bilibili.com/detail/mc12345",
    reason: "Set XXX_COMIC_BILIBILI_COOKIE explicitly to call ComicDetail and GetImageIndex when required. Browser Cookie storage is not read.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct BilibiliMangaAdapter;

impl BilibiliMangaAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for BilibiliMangaAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        // This type is zero-sized and only exists to keep the site identity explicit.
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for BilibiliMangaAdapter {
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
    api_hosts: &["manga.bilibili.com"],
    image_hosts: &["hdslb.com", "biliimg.com", "bilivideo.com"],
    image_headers: |_| headers("https://manga.bilibili.com/", true),
    concurrency: 1,
    delay_ms: 500,
    credential: Some("XXX_COMIC_BILIBILI_COOKIE"),
    resolve,
};
fn headers(page: &str, image: bool) -> HeaderMap {
    let mut h = referer(page);
    const UA: &str = concat!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ",
        "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    );
    for (name, value) in [
        ("origin", "https://manga.bilibili.com"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-dest", "empty"),
        (
            "sec-fetch-site",
            if image { "cross-site" } else { "same-origin" },
        ),
        (
            "accept",
            if image {
                "*/*"
            } else {
                "application/json, text/plain, */*"
            },
        ),
        ("user-agent", UA),
        (
            "sec-ch-ua",
            r#""Google Chrome";v="131", "Chromium";v="131", "Not_A Brand";v="24""#,
        ),
        ("sec-ch-ua-mobile", "?0"),
        ("sec-ch-ua-platform", r#""Windows""#),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    h
}
fn rpc(session: &mut Session, method: &str, page: &str, body: Value) -> Result<Value, String> {
    let mut h = headers(page, false);
    h.insert(
        "content-type",
        HeaderValue::from_static("application/json;charset=UTF-8"),
    );
    h.insert("priority", HeaderValue::from_static("u=1, i"));
    if let Some(cookie) = &session.credential {
        h.insert("cookie", secret(cookie)?);
    }
    let url =
        format!("https://manga.bilibili.com/twirp/comic.v1.Comic/{method}?device=pc&platform=web");
    let text = session.request(&url, &h, Some(&body.to_string()))?;
    let mut reply: Value =
        serde_json::from_str(&text).map_err(|_| format!("{method}: invalid JSON"))?;
    let code = reply["code"].as_i64().ok_or("Missing Twirp code")?;
    match code {
        0 if !reply["data"].is_null() => Ok(reply["data"].take()),
        99 => Err(format!(
            "{method} returned business code 99. Configure XXX_COMIC_BILIBILI_COOKIE explicitly before calling ComicDetail/GetImageIndex. Browser Cookie storage is not read."
        )),
        _ => Err(format!("{method} rejected or missing data (code {code}).")),
    }
}
fn parse_detail(data: &Value, id: u64) -> Result<Book, String> {
    if data["id"].as_u64() != Some(id) {
        return Err("ComicDetail work ID mismatch".into());
    }
    let metadata = Metadata {
        title: data["title"].as_str().map(str::to_owned),
        authors: data["authors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str().map(str::to_owned))
            .collect(),
        description: data["evaluate"].as_str().map(str::to_owned),
        ..Default::default()
    };
    let mut chapters = Vec::new();
    for ep in data["ep_list"]
        .as_array()
        .ok_or("Missing ep_list")?
        .iter()
        .rev()
    {
        let eid = ep["id"].as_u64().ok_or("Invalid episode ID")?;
        let short = ep["short_title"].as_str().unwrap_or("");
        let title = ep["title"].as_str().unwrap_or("");
        let label = if title == short {
            title.to_string()
        } else {
            format!("{short} {title}").trim().to_string()
        };
        chapters.push(Entry::new(
            eid,
            label,
            format!("https://manga.bilibili.com/mc{id}/{eid}"),
        ));
    }
    Ok(Book { metadata, chapters })
}
fn resolve(session: &mut Session, id: &str) -> Result<Book, String> {
    let id = id
        .trim_start_matches("mc")
        .parse::<u64>()
        .map_err(|_| "Invalid comic ID")?;
    let data = rpc(
        session,
        "ComicDetail",
        &format!("https://manga.bilibili.com/detail/mc{id}?from=manga_person"),
        json!({"comic_id":id}),
    )?;
    let mut book = parse_detail(&data, id)?;
    if let Some(limit) = session.limit {
        let entry = session.select(&mut book.chapters)?;
        let eid = entry.id.parse::<u64>().map_err(|_| "Invalid episode ID")?;
        if data["ep_list"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == eid && e["is_locked"] == true)
        {
            return Err(
                "Episode locked. Select an authorized episode and set XXX_COMIC_BILIBILI_COOKIE."
                    .into(),
            );
        }
        let index = rpc(session, "GetImageIndex", &entry.url, json!({"ep_id":eid}))?;
        for image in index["images"]
            .as_array()
            .ok_or("Missing image index")?
            .iter()
            .take(limit)
        {
            let path = image["path"].as_str().ok_or("Missing image path")?;
            let token = rpc(
                session,
                "ImageToken",
                &entry.url,
                json!({"urls":json!([path]).to_string()}),
            )?;
            let url = token[0]["complete_url"]
                .as_str()
                .ok_or("Missing ImageToken complete_url")?;
            if token[0]["hit_encrpyt"] == true
                || reqwest::Url::parse(url).is_ok_and(|u| u.query_pairs().any(|(k, _)| k == "cpx"))
            {
                return Err("ImageToken indicates protected media (cpx). This downloader only accepts directly readable images.".into());
            }
            entry.images.push(url.into());
        }
    }
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_detail_index_and_each_image_token() {
        let mut session = Session::scripted(Box::new(|url, h, body| {
            assert!(h["cookie"].is_sensitive());
            let body: Value = serde_json::from_str(body.unwrap()).unwrap();
            assert!(url.ends_with("?device=pc&platform=web"));
            let data = if url.contains("/ComicDetail?") {
                assert_eq!(body, json!({"comic_id":7}));
                json!({"id":7,"title":"sample","ep_list":[{"id":9},{"id":8,"short_title":"1","title":"first"}]})
            } else if url.contains("/GetImageIndex?") {
                assert_eq!(body, json!({"ep_id":8}));
                assert_eq!(h["referer"], "https://manga.bilibili.com/mc7/8");
                json!({"images":[{"path":"a"},{"path":"b"}]})
            } else {
                assert!(url.contains("/ImageToken?"));
                let paths: Vec<String> =
                    serde_json::from_str(body["urls"].as_str().unwrap()).unwrap();
                assert_eq!(paths.len(), 1);
                json!([{"complete_url":format!("https://i.hdslb.com/{}",paths[0])}])
            };
            Ok((200, json!({"code":0,"data":data}).to_string()))
        }));
        session.credential = Some("fixture".into());
        let book = resolve(&mut session, "mc7").unwrap();
        assert_eq!(book.chapters[0].title, "1 first");
        assert_eq!(
            book.chapters[0].images,
            ["https://i.hdslb.com/a", "https://i.hdslb.com/b"]
        );
        assert!(!(LIVE.image_headers)("").contains_key("cookie"));
    }

    #[test]
    fn code_99_does_not_leak_response() {
        let mut session = Session::scripted(Box::new(|_, _, _| {
            Ok((200, json!({"code":99,"msg":"sensitive"}).to_string()))
        }));
        let err = resolve(&mut session, "mc123").err().unwrap();
        assert!(err.contains("business code 99"));
        assert!(err.contains("XXX_COMIC_BILIBILI_COOKIE"));
        assert!(err.contains("ComicDetail/GetImageIndex"));
        assert!(err.contains("Browser Cookie storage is not read"));
        assert!(!err.contains("sensitive"));
    }
}
