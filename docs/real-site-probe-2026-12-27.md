# Five-site live verification report

The live checks ran on December 27, 2026. All artifacts and per-site JSON reports were written under `/tmp/xxx-comic-*`. No artifact, image, archive, cache, or credential was added to the repository.

The upstream public-flow evidence and the follow-up Manhuagui timeout check are documented in [`upstream-public-flow-2026-12-27.md`](upstream-public-flow-2026-12-27.md).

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
