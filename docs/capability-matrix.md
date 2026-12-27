# Adapter capability matrix

The runtime registry in `xxx-comic-core::registry` is authoritative. URL mode uses each site's reviewed upstream request sequence. Fixture mode remains offline and only checks URL boundaries.

| Adapter ID | Status | Upstream entry and request sequence | Parser and image locator | Credentials, headers, retry and concurrency |
| --- | --- | --- | --- | --- |
| `bilibili-manga` | implemented | `ComicDetail` Twirp, then `GetImageIndex` per episode, then `ImageToken` per image | JSON `ep_list`, `images[].path`, and `complete_url`. Protected `cpx` media is rejected | Optional `XXX_COMIC_BILIBILI_COOKIE`. Browser-style JSON headers and referer. Upstream retries 3 times. Chapter concurrency 1, 300-800ms pacing. |
| `manhuagui` | implemented | Work HTML, selected chapter HTML | CSS chapter lists, LZ-String `__VIEWSTATE`, and the upstream packed chapter dictionary. `sl.e` and `sl.m` are appended to each `i.hamreus.com` URL | No account configured. Image referer is the work site. Upstream API and image retry policy is 3 retries. Image concurrency 10. |
| `wnacg` | implemented | Album index HTML, then `photos-gallery-aid-<id>.html` | CSS metadata plus the `var imglist` object. `fast_img_host` is removed, favorite placeholder is filtered, and `//` locators receive HTTPS | No account configured. Site referer is sent. Upstream image concurrency 10 and 1-second image interval. |
| `hitomi` | implemented | `/galleries/<id>.js`, then `/gg.js` when pages are requested | `galleryinfo` JSON, `gg.js` routing cases, hash path and WebP CDN construction | No account configured. `https://hitomi.la/` image referer. Upstream image retry max 20 and image concurrency 4. |
| `copymanga` | implemented | API v3 `comic2`, paginated group chapter endpoints, then `chapter2` for pages | JSON `comic`, groups, chapter contents and `words`. Page URLs upgrade `.c800x.` to `.c1500x.` and are ordered by `words` | Optional `XXX_COMIC_COPYMANGA_TOKEN`, required by `chapter2`. API headers match upstream. API retry total 5 seconds and image retry 3 times. Chapter concurrency 3 and image concurrency 30. API/image hosts can be explicitly overridden with `XXX_COMIC_COPYMANGA_API_HOST` and `XXX_COMIC_COPYMANGA_IMAGE_HOST`. |
| `hanimeone` | implemented | Public static HTML work and visible chapter page | HTML metadata, chapter entry and image locator | Offline fixture by default. |
| `jmcomic` | implemented | Fixed-argv `jmcomic-cli info` and `download` delegation | Formal CLI JSON and generated manifest | Explicit executable/domain configuration. No hardcoded account or Cookie. |

The five site adapters keep signed or expiring query parameters in memory for requests. Reports and manifests redact query strings from locators. URL mode requires `--network`. The output directory is always user supplied and should point to `/tmp` for real-site checks.
