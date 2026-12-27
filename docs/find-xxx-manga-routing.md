# find-book 到 find-xxx-manga 路由

本项目的 adapter 报告使用 `find-book.adapter.v1`。类别路由仍由外层技能负责，不能把 adapter 报告直接当成 `find-book.request.v2`、`find-book.dispatch.v2` 或 `find-book.result.v2`。

## 路由链

```text
find-book request.v2
  -> adult_manga dispatch.v2
  -> find-xxx-manga category skill
  -> xxx-comic-cli registry adapter
  -> find-book.adapter.v1 ProbeReport
  -> explicit legacy_v1_bridge when an outer legacy consumer requires it
```

`find-xxx-manga` 必须保留原始请求、授权、目的、范围、证据、失败阶段、`next_actions` 和 `writes`。普通漫画和成人漫画仍是不同类别，不能因为站点存在就自动把普通漫画改路由到 `adult_manga`。

## 当前站点矩阵

| route key | status | allowed operation | handoff |
| --- | --- | --- | --- |
| `hanimeone` | confirmed/implemented | read-only metadata and visible-entry probe | `xxx-comic-cli` HanimeOne adapter |
| `jmcomic` | confirmed/implemented | URL/ID boundary, structured info, chapter listing and fixed-argv download delegation | `jmcomic-cli info <COMIC_ID> --json`, then `jmcomic-cli download <COMIC_ID> --chapter <CHAPTER_ID>` |
| `bilibili-manga` | candidate/probe-only | URL/ID boundary fixture only | return `unavailable`, do not request login/API/images |
| `manhuagui` | candidate/probe-only | URL/ID/chapter boundary fixture only | return `unavailable`, do not parse hidden state/images |
| `wnacg` | candidate/probe-only | URL/ID/chapter boundary fixture only | return `unavailable`, do not execute page scripts |
| `hitomi` | candidate/probe-only | gallery URL/ID boundary fixture only | return `unavailable`, do not derive image URLs |
| `copymanga` | candidate/probe-only | slug URL/chapter boundary fixture only | return `unavailable`, do not call site client/download API |

The runtime registry is authoritative for machine-readable state. The table in this document is routing guidance and must stay consistent with `xxx-comic-cli adapters`.

## Failure and handoff rules

- A matching probe-only URL returns `status=unavailable`, `stage_receipts`, `errors`, `limitations`, `next_actions`, `provenance` and `writes.performed=false`.
- An unsupported host or path returns a structured failed/error report when invoked through the CLI.
- A probe-only result never means that chapters, pages, assets, completeness, download or export were verified.
- No station is silently substituted when the user requested a named unavailable site. The outer category layer decides whether to retry a confirmed route or report the gap.
- Readest and Koofr remain outside this route. No import or write handoff is available in this repository.
