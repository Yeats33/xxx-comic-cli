# Adapter capability matrix

The runtime registry in `xxx-comic-core::registry` is authoritative. This table is the human-readable view of the same seven entries. `implemented` and `probe-only` are registration states, while a probe-only operation returns `unavailable` with an executable receipt.

| Adapter ID | Status | Official hosts | Candidate hosts | Capabilities | Default policy | Reason / boundary |
| --- | --- | --- | --- | --- | --- | --- |
| `hanimeone` | `implemented` | `hanimeone.me` | none | identify work, edition, chapters, assets, metadata, download, export | offline | public static HTML metadata, first chapter image locator, explicit adult rating and one-page download |
| `jmcomic` | `blocked` | `18comic.vip`, `jmcomic.vip` | `18comic.org`, `jmcomic.org` | identify work, edition, explicit CLI delegation | offline | current public entry redirects to a domain-parking page. Formal `jmcomic-cli info <COMIC_ID>` JSON is required before downloads |
| `bilibili-manga` | `probe-only` | `manga.bilibili.com` | `www.bilibili.com` | identify work | offline | JSON/login/token and chapter parsing are not implemented |
| `manhuagui` | `probe-only` | `www.manhuagui.com`, `manhuagui.com` | none | identify work | offline | HTML state and image-list parsing are not implemented |
| `wnacg` | `probe-only` | `www.wnacg.com`, `wnacg.com` | none | identify work | offline | page JavaScript is never executed or parsed |
| `hitomi` | `probe-only` | `hitomi.la` | `ltn.hitomi.la`, `n.hitomi.la` | identify work | offline | gallery API, hash and image URL derivation are not implemented |
| `copymanga` | `probe-only` | `www.copymanga.tv`, `copymanga.tv` | `www.copymanga.site`, `copymanga.site` | identify work | offline | client, chapter API and download parsing are not implemented |

Every row has a stable CLI-visible ID. Run `xxx-comic-cli adapters` to inspect serialized default policies, reasons and fixture URLs directly from the registry.
