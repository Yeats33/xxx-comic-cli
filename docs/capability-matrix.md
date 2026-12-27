# Adapter capability matrix

The runtime registry in `xxx-comic-core::registry` is authoritative. This table is the human-readable view of the same seven entries. `implemented` and `probe-only` are registration states, while a probe-only operation returns `unavailable` with an executable receipt.

| Adapter ID | Status | Official hosts | Candidate hosts | Capabilities | Default policy | Reason / boundary |
| --- | --- | --- | --- | --- | --- | --- |
| `hanimeone` | `implemented` | `hanimeone.me` | none | identify work, edition, chapters, assets, metadata, download, export | offline | public static HTML metadata, first chapter image locator, explicit adult rating and one-page download |
| `jmcomic` | `implemented` | `18comic.vip`, `jmcomic.vip` | `18comic.org`, `jmcomic.org`, `www.cdnhth.net`, `www.cdnbea.net` | identify work, edition, chapters, fixed-argv CLI download, manifest verify/export | offline metadata plus delegated public CLI | formal `jmcomic-cli info <COMIC_ID> --json` and `download <COMIC_ID> --chapter <CHAPTER_ID>` are used with an ephemeral credential-free data directory |
| `bilibili-manga` | `probe-only` | `manga.bilibili.com` | `www.bilibili.com` | identify work | offline | 2026-12-27 detail HTML is a JavaScript-required shell with no static chapter or image locators. ComicDetail requires an ultra_sign request signature and GetImageIndex requires Cookie or app access_key. No credentials, signature synthesis or script execution is allowed |
| `manhuagui` | `probe-only` | `www.manhuagui.com`, `manhuagui.com` | none | identify work | offline | Work/chapter HTML is reachable and exposes a 61-page boundary, but image locators are inside an obfuscated eval payload. The page also prohibits downloads |
| `wnacg` | `probe-only` | `www.wnacg.com`, `wnacg.com` | none | identify work | offline | Work, reader, and item HTML are reachable. Image URLs are embedded in an inline `mReader.initData` script, and the work has no explicit adult/age declaration |
| `hitomi` | `probe-only` | `hitomi.la` | `ltn.hitomi.la`, `n.hitomi.la` | identify work | offline | Static response is an empty shell loading `/galleries/<id>.js`; it contains no explicit adult age boundary and no static image locators |
| `copymanga` | `probe-only` | `www.copymanga.tv`, `copymanga.tv` | `www.copymanga.site`, `copymanga.site` | identify work | offline | `.tv` did not resolve, `.site` failed TLS verification, and reachable copy20.com API routes returned an empty search result or server-upgrade page. No public work contract was available |

Every row has a stable CLI-visible ID. Run `xxx-comic-cli adapters` to inspect serialized default policies, reasons and fixture URLs directly from the registry.
