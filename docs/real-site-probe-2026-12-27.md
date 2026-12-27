# Five-site live verification report

The live checks ran on December 27, 2026. All artifacts and per-site JSON reports were written under `/tmp/xxx-comic-*`. No artifact, image, archive, cache, or credential was added to the repository.

The upstream public-flow evidence and the follow-up Manhuagui timeout check are documented in [`upstream-public-flow-2026-12-27.md`](upstream-public-flow-2026-12-27.md).

## Three-site recheck

The three requested adapters were rechecked from the current `main` commit with
Rust toolchain `1.99.1`. The explicit credential variables were absent from the
task environment. No browser storage, credential file, token guess, login flow,
CAPTCHA bypass, response fabrication, image, archive, or cache was used.

The per-site command used the public test works below and limited the download
attempt to two pages.

```bash
python3 scripts/live-check.py /tmp/xxx-comic-current-target/debug/xxx-comic-cli bilibili-manga https://manga.bilibili.com/detail/mc12345 --pages 2
python3 scripts/live-check.py /tmp/xxx-comic-current-target/debug/xxx-comic-cli copymanga https://www.copymanga.tv/comic/haizeiwang --pages 2
python3 scripts/live-check.py /tmp/xxx-comic-current-target/debug/xxx-comic-cli manhuagui https://www.manhuagui.com/comic/12345/ --pages 2
```

Each command ran discovery, info, chapters, and download. Verify and the three
archive exporters were recorded as skipped when a valid manifest was unavailable.
The exact stage JSON and a concise field-level summary are retained in `/tmp`.

| Site | Selected work | Result | Summary |
| --- | --- | --- | --- |
| Bilibili Manga | `mc12345` | blocked | `ComicDetail` returned business code 99 and the blocked response instructs the user to explicitly configure `XXX_COMIC_BILIBILI_COOKIE` before `ComicDetail/GetImageIndex`. Browser Cookie storage is not read. No work, chapter, image, failed-page, hash, or manifest data was produced. |
| CopyManga | `haizeiwang` | blocked at download | Public `comic2` and paginated chapter discovery succeeded for `海贼王`, work `copymanga:haizeiwang`, with 407 chapters. The blocked response explains that `chapter2` requires the user to explicitly configure `XXX_COMIC_COPYMANGA_TOKEN`. |
| Manhuagui | `12345` | blocked by current network | The public work request timed out after four adapter attempts. The next action is to retry later because the public endpoint is unreachable. The response does not suggest bypassing access controls. No work, chapter, image, failed-page, hash, or manifest data was produced. |

The exact reports and summaries are

- `/tmp/xxx-comic-bilibili-manga-2h0lbwla/report.json`
- `/tmp/xxx-comic-bilibili-manga-2h0lbwla/summary.json`
- `/tmp/xxx-comic-copymanga-xpystmav/report.json`
- `/tmp/xxx-comic-copymanga-xpystmav/summary.json`
- `/tmp/xxx-comic-manhuagui-yiljd11t/report.json`
- `/tmp/xxx-comic-manhuagui-yiljd11t/summary.json`

The post-change blocked JSON checks were also written to

- `/tmp/xxx-comic-bilibili-blocked-v2.json`
- `/tmp/xxx-comic-copymanga-blocked-v2.json`
- `/tmp/xxx-comic-manhuagui-blocked-v2.json`

## Upstream implementation comparison

- Bilibili Manga uses `ComicDetail`, `GetImageIndex`, and `ImageToken` Twirp calls with browser-style headers. Protected `cpx` media is rejected, and API authorization uses explicit `XXX_COMIC_BILIBILI_COOKIE`.
- Manhuagui uses work HTML chapter lists, LZ-String hidden HTML, a packed chapter dictionary, and `sl.e` plus `sl.m` query authentication. This follows upstream PR #54, which was open during the review.
- WNACG uses the album page and gallery page, parses `var imglist`, removes the favorite placeholder, and keeps image `verify` query only in memory.
- Hitomi uses `/galleries/<id>.js`, `/gg.js`, upstream hash paths and shard routing, then constructs WebP CDN URLs.
- CopyManga uses API v3 `comic2`, paginated group chapters, and authorized `chapter2`. It sends upstream mobile client headers and upgrades `.c800x.` to `.c1500x.`.
- Old JMComic was consulted for request order, `tokenparam`, retry and concurrency only. No old project code was copied.

## JSON reports

| Site | Result | Evidence |
| --- | --- | --- |
| Bilibili Manga | blocked | `ComicDetail` returned business code 99. A complete `XXX_COMIC_BILIBILI_COOKIE` is required. |
| Manhuagui | blocked by current network | Earlier discovery parsed title `假象桃花期`, a 61-page boundary and one locator. The initial image response was 404 because `sl.e/sl.m` was absent. After PR #54 was applied, the endpoint timed out, so post-PR image success is not claimed. |
| WNACG | success | Work `362776`, two pages downloaded and verified. CBZ, EPUB, PDF export and PDF image inspection succeeded. One `.jpg` locator returned WebP, so the downloader renamed by validated signature. |
| Hitomi | success | Gallery `4436244`, two pages downloaded and verified. `galleryinfo` and `gg.js` parsed successfully. CBZ, EPUB, PDF export and PDF image inspection succeeded. |
| CopyManga | blocked | API returned HTTP 210, matching the upstream app's risk/update rejection. An explicit token and current official client/account access may be required. |

## Full test commands

```bash
export RUSTUP_TOOLCHAIN=1.99.1
export CARGO_TARGET_DIR=/tmp/xxx-261-upstream/target
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 scripts/live-check.py /tmp/xxx-261-upstream/target/debug/xxx-comic-cli wnacg https://www.wnacg.com/photos-index-aid-362776.html --pages 2
python3 scripts/live-check.py /tmp/xxx-261-upstream/target/debug/xxx-comic-cli hitomi https://hitomi.la/galleries/4436244.html --pages 2
python3 scripts/live-check.py /tmp/xxx-261-upstream/target/debug/xxx-comic-cli manhuagui https://www.manhuagui.com/comic/12345/ --pages 2
python3 scripts/live-check.py /tmp/xxx-261-upstream/target/debug/xxx-comic-cli bilibili-manga https://manga.bilibili.com/detail/mc12345 --pages 2
python3 scripts/live-check.py /tmp/xxx-261-upstream/target/debug/xxx-comic-cli copymanga https://www.copymanga.tv/comic/haizeiwang --pages 2
```
