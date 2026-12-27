# Cross-site search probe

The public metadata search checks ran on December 27, 2026. Requests used a
descriptive xxx-comic-cli/0.1 user agent, HTTPS, no browser storage, no
credentials and no access-control bypass. Static HTML and JSON routes were
checked after robots.txt when the host provided one. No response body or
comic image was added to the repository.

## CLI verification

The implemented paths were exercised with the following commands.

RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter wnacg --query '海贼王' --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter hanimeone --query Obedience --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter jmcomic --query '海贼王' --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter auto --query '海贼王' --json

The WNACG response returned HTTP 200 from https://www.wnacg.com/robots.txt
and the public https://www.wnacg.com/search/?q=... route. The CLI parsed 24
candidate IDs and titles. A candidate has a source URL such as
https://www.wnacg.com/photos-index-aid-419547.html. The search response did
not expose author, cover, page count or image dimensions, so those fields are
null.

The HanimeOne response returned HTTP 200 from
https://hanimeone.me/robots.txt and
https://hanimeone.me/comics/search?query=Obedience. The CLI parsed 16
candidate IDs and titles. Author, alias, chapter count, page count, cover and
image dimensions were absent from the static result cards and remain null.

The formal JMComic release at
/root/.local/lib/book-jmcomic/jmcomic-cli returned exit code 0 for
search '海贼王' --json. The CLI parsed 80 candidates with ID, title and
author fields. The delegated search output did not include detail chapter or
image quality fields, so those remain null until a candidate is passed to
info.

The CopyManga public API route
https://api.copy202601.com/api/v3/search/comic?limit=20&q=... returned HTTP
200 during the first probe with a valid JSON envelope and an empty result list
for the tested query. Later repeated requests returned HTTP 403, which is
reported as blocked by the CLI rather than converted to an empty success.

## Blocked routes

| Adapter | Probe result | Evidence and boundary |
| --- | --- | --- |
| Bilibili Manga | blocked | https://manga.bilibili.com/robots.txt returned HTTP 404. The known adapter route is work-ID based ComicDetail, and no public title/author search method was verified. |
| Manhuagui | blocked | https://www.manhuagui.com/robots.txt and the guessed public search path timed out during the probe. The CLI reports retry later and does not bypass access controls. |
| Hitomi | blocked | https://hitomi.la/robots.txt returned HTTP 200 and https://hitomi.la/search.html?query=... returned HTTP 200, but only an HTML shell. Search results require client-side requests, which the adapter does not execute. |

search --adapter auto returns one result object per registered adapter. A
blocked result includes status, a blocking reason, next action, endpoint and
evidence. The result schema is xxx-comic.search.v1.
