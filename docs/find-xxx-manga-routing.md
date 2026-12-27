# find-book 到 find-xxx-manga 路由

本项目的 adapter 报告使用 `find-book.adapter.v1`。类别路由仍由外层技能负责，不能把 adapter 报告直接当成 `find-book.request.v2`、`find-book.dispatch.v2` 或 `find-book.result.v2`。

## 当前站点矩阵

| route key | status | allowed operation | handoff |
| --- | --- | --- | --- |
| `hanimeone` | confirmed/implemented | read-only metadata and visible-entry probe | `xxx-comic-cli` HanimeOne adapter |
| `jmcomic` | confirmed/implemented | URL/ID boundary, structured info, chapter listing and fixed-argv download delegation | `jmcomic-cli` fixed argv |
| `bilibili-manga` | implemented | live Twirp metadata and chapter API, explicit Cookie for protected access | return `blocked` when Cookie/signature prerequisite is absent, and tell the user to explicitly configure `XXX_COMIC_BILIBILI_COOKIE` without reading browser storage |
| `manhuagui` | implemented | live HTML/LZ-String/packed payload parsing with expiring image query | return `blocked` when the public endpoint is unreachable, recommend retrying later, and never suggest bypassing access controls |
| `wnacg` | implemented | live album/gallery object parsing and image download | return `blocked` when host or access boundary cannot be verified |
| `hitomi` | implemented | live galleryinfo, gg.js routing and WebP URL construction | return `blocked` when gallery response or CDN is unreachable |
| `copymanga` | implemented | live API v3 metadata, paginated chapters and authorized chapter2 | return `blocked` for HTTP 210 or absent explicit token, and tell the user to explicitly configure `XXX_COMIC_COPYMANGA_TOKEN` |

Offline fixture mode returns `status=unavailable` URL-boundary receipts. URL mode runs the site adapter and returns `succeeded` or structured `blocked` evidence. A blocked live result never means that chapters, pages, assets, completeness, download or export were verified. Readest and Koofr remain outside this route.
