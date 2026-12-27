use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::{
    adapter::{AdapterError, ComicAdapter},
    model::{AdapterCapability, FetchPolicy},
    report::ProbeReport,
};
use crate::{
    live::{secret, Book, Entry, LiveSite, Session},
    model::Metadata,
};
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::Value;

pub const DEFINITION: SiteDefinition = SiteDefinition {
    id: "copymanga",
    official_hosts: &["www.copymanga.tv", "copymanga.tv"],
    candidate_hosts: &["www.copymanga.site", "copymanga.site"],
    work_pattern: r"^https://(?:www\.)?copymanga\.(?:tv|site)/comic/(?P<id>[A-Za-z0-9_-]+)(?:/|[?#]|$)",
    chapter_pattern: r"^https://(?:www\.)?copymanga\.(?:tv|site)/comic/(?P<work>[A-Za-z0-9_-]+)/chapter/(?P<chapter>[A-Za-z0-9_-]+)(?:[/?#]|$)",
    fixture_url: "https://www.copymanga.tv/comic/example-work/",
    reason: "Set XXX_COMIC_COPYMANGA_TOKEN explicitly for chapter2. Browser credentials and generated accounts are not used.",
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CopymangaAdapter;

impl CopymangaAdapter {
    pub fn adapter(self) -> ProbeOnlyAdapter {
        ProbeOnlyAdapter::new(DEFINITION)
    }
}

impl std::ops::Deref for CopymangaAdapter {
    type Target = ProbeOnlyAdapter;
    fn deref(&self) -> &Self::Target {
        static ADAPTER: ProbeOnlyAdapter = ProbeOnlyAdapter::new(DEFINITION);
        &ADAPTER
    }
}

impl ComicAdapter for CopymangaAdapter {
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
    api_host_env: Some("XXX_COMIC_COPYMANGA_API_HOST"),
    image_host_env: Some("XXX_COMIC_COPYMANGA_IMAGE_HOST"),
    api_hosts: &["api.copy202601.com"],
    image_hosts: &["copy202601.com"],
    image_headers: |_| HeaderMap::new(),
    concurrency: 30,
    delay_ms: 0,
    credential: Some("XXX_COMIC_COPYMANGA_TOKEN"),
    resolve,
};
fn get(session: &mut Session, path: &str, chapter: bool) -> Result<Value, String> {
    let mut h = HeaderMap::new();
    for (k, v) in [
        ("user-agent", "COPY/3.0.0"),
        ("accept", "application/json"),
        ("version", "2025.08.15"),
        ("platform", "1"),
        ("webp", "1"),
        ("region", "1"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    if chapter {
        let token = session
            .credential
            .as_ref()
            .ok_or("CopyManga chapter2 requires the user to explicitly configure XXX_COMIC_COPYMANGA_TOKEN. Browser credentials and generated accounts are not used.")?;
        h.insert("authorization", secret(&format!("Token {token}"))?);
    }
    let url = format!("https://{}/api/v3/{path}", session.api_host);
    let text = session.request(&url, &h, None).map_err(|err| {
        if session.status == Some(210) {
            "CopyManga HTTP 210. Check current official client and account requirements."
                .to_string()
        } else {
            err
        }
    })?;
    let mut json: Value = serde_json::from_str(&text).map_err(|_| "Invalid CopyManga JSON")?;
    let code = json["code"].as_i64().ok_or("Missing CopyManga code")?;
    if code != 200 {
        return Err(format!(
            "CopyManga API code {code}. Check current client and account authorization."
        ));
    }
    Ok(json["results"].take())
}
fn path_part(s: &str) -> Result<&str, String> {
    if s.is_empty()
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err("Invalid CopyManga path component".into());
    }
    Ok(s)
}
fn resolve(session: &mut Session, id: &str) -> Result<Book, String> {
    let data = get(session, &format!("comic2/{id}?platform=1"), false)?;
    let comic = &data["comic"];
    if comic["path_word"] != id {
        return Err("CopyManga work ID mismatch".into());
    }
    let metadata = Metadata {
        title: comic["name"].as_str().map(str::to_owned),
        description: comic["brief"].as_str().map(str::to_owned),
        authors: comic["author"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str().map(str::to_owned))
            .collect(),
        ..Default::default()
    };
    let mut chapters = vec![];
    for group in data["groups"].as_object().ok_or("Missing groups")?.keys() {
        let group = path_part(group)?;
        let mut entries = vec![];
        let mut offset = 0;
        loop {
            let page = get(
                session,
                &format!("comic/{id}/group/{group}/chapters?limit=100&offset={offset}"),
                false,
            )?;
            let total = page["total"].as_u64().ok_or("Missing group size")?;
            let list = page["list"].as_array().ok_or("Missing chapter list")?;
            for item in list {
                let uuid = path_part(item["uuid"].as_str().ok_or("Missing chapter UUID")?)?;
                let order = item["ordered"].as_i64().ok_or("Missing chapter order")?;
                let entry = Entry::new(
                    uuid,
                    item["name"].as_str().unwrap_or(uuid),
                    format!("https://www.copymanga.tv/comic/{id}/chapter/{uuid}"),
                );
                entries.push((order, entry));
            }
            offset += 100;
            if offset >= total {
                if entries.len() as u64 != total {
                    return Err("Incomplete CopyManga group".into());
                }
                break;
            }
            if list.is_empty() {
                return Err("Empty intermediate chapter page".into());
            }
        }
        entries.sort_by_key(|(order, _)| *order);
        chapters.extend(entries.into_iter().map(|(_, entry)| entry));
    }
    if session.limit.is_some() {
        let entry = session.select(&mut chapters)?;
        let result = get(
            session,
            &format!("comic/{id}/chapter2/{}?platform=1", entry.id),
            true,
        )?;
        if result["is_lock"] == true || result["is_banned"] == true {
            return Err("CopyManga chapter not authorized".into());
        }
        if result["chapter"]["uuid"] != entry.id {
            return Err("CopyManga chapter identity mismatch".into());
        }
        entry.images = ordered_images(&result["chapter"])?;
    }
    Ok(Book { metadata, chapters })
}
fn ordered_images(chapter: &Value) -> Result<Vec<String>, String> {
    let contents = chapter["contents"].as_array().ok_or("Missing contents")?;
    let words = chapter["words"].as_array().ok_or("Missing words")?;
    if words.len() != contents.len() {
        return Err("Invalid page order length".into());
    }
    let mut pages = std::collections::BTreeMap::new();
    for (content, index) in contents.iter().zip(words) {
        let index = index.as_u64().ok_or("Invalid page order")?;
        let url = content["url"]
            .as_str()
            .ok_or("Missing page URL")?
            .replace(".c800x.", ".c1500x.");
        if pages.insert(index, url).is_some() {
            return Err("Duplicate page order".into());
        }
    }
    Ok(pages.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn groups_then_authorized_chapter_and_page_order() {
        let mut session = Session::scripted(Box::new(|url, h, _| {
            assert_eq!(h["platform"], "1");
            assert_eq!(h["user-agent"], "COPY/3.0.0");
            let path = url.strip_prefix("https://api.example.org/api/v3/").unwrap();
            assert_eq!(h.contains_key("authorization"), path.contains("chapter2"));
            let results = match path {
                "comic2/slug?platform=1" => {
                    json!({"comic":{"name":"sample","path_word":"slug"},"groups":{"default":{}}})
                }
                "comic/slug/group/default/chapters?limit=100&offset=0" => {
                    json!({"total":2,"list":[{"uuid":"second","ordered":20},{"uuid":"first","ordered":10}]})
                }
                "comic/slug/chapter2/second?platform=1" => {
                    assert!(h["authorization"].is_sensitive());
                    json!({"chapter":{"uuid":"second","words":[1,0],"contents":[{"url":"b.c800x.jpg"},{"url":"a.c800x.jpg"}]}})
                }
                _ => panic!("unexpected request"),
            };
            Ok((200, json!({"code":200,"results":results}).to_string()))
        }));
        session.chapter = Some("second".into());
        let missing_token = resolve(&mut session, "slug").err().unwrap();
        assert!(missing_token.contains("chapter2"));
        assert!(missing_token.contains("XXX_COMIC_COPYMANGA_TOKEN"));
        assert!(missing_token.contains("explicitly configure"));
        assert!(missing_token.contains("Browser credentials"));
        session.credential = Some("fixture".into());
        let book = resolve(&mut session, "slug").unwrap();
        assert_eq!(book.chapters[0].id, "first");
        assert_eq!(book.chapters[1].images, ["a.c1500x.jpg", "b.c1500x.jpg"]);
        assert!(
            ordered_images(&json!({"words":[1,1],"contents":[{"url":"a"},{"url":"b"}]})).is_err()
        );
    }

    #[test]
    fn risk_response_stops_without_retrying_accounts() {
        let mut session = Session::scripted(Box::new(|_, _, _| Ok((210, "private".into()))));
        let err = resolve(&mut session, "sample").err().unwrap();
        assert!(err.contains("210") && !err.contains("private"));
    }
}
