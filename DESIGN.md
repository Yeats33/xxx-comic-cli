# xxx-comic-cli 设计与迁移边界

## 目标

新项目是独立的站点无关 CLI。站点差异进入 adapter，稳定 core 只表达 `Work`、`Edition`、`Chapter`、`Page`、`Asset`、`Metadata`、`Provenance`、`AdapterCapability`、`FetchPolicy`、`ProbeReport` 和未来任务模型。

`Work` 表示作品身份。`Edition` 表示同一作品在站点、语言或范围下的版本。`Chapter` 表示版本内有顺序的入口。`Page` 表示章节内顺序的页面。`Asset` 表示封面或页面资源 locator。`Provenance` 记录 adapter、来源 URL 和证据引用。

## Adapter registry

`xxx-comic-core::registry` 是运行时能力矩阵。每个注册项包含稳定 `adapter_id`、`category_id`、官方 host、候选 host、能力、默认 `FetchPolicy`、`AdapterStatus`、原因和 contract fixture URL。CLI 从同一 registry 生成 `adapters` 输出和 probe 选择，避免只在 README 声明能力。

首批状态如下。

| ID | 状态 | 能力边界 |
| --- | --- | --- |
| `hanimeone` | `implemented` | 只读 HTML 元数据、可见章节入口和图片 locator |
| `jmcomic` | `implemented` | URL/ID 识别和显式注入式 `jmcomic-cli info` 委托 |
| `bilibili-manga` | `probe-only` | 作品 ID、URL 边界、不可用回执 |
| `manhuagui` | `probe-only` | 作品 ID、章节入口边界、不可用回执 |
| `wnacg` | `probe-only` | 作品 ID、章节入口边界、不可用回执 |
| `hitomi` | `probe-only` | gallery ID、入口边界、不可用回执 |
| `copymanga` | `probe-only` | slug ID、章节入口边界、不可用回执 |

新增五站点使用独立站点模块提供 `SiteDefinition`。它们共享站点无关的 probe-only 执行壳，不共享站点特有 parser。`probe_html` 对已匹配 URL 返回 `ProbeStatus::Unavailable`，并写入限制、错误、下一步和不可用 stage receipt。它不会把 URL 入口伪装成完整漫画。

## 契约

`ProbeReport` 是独立的 `find-book.adapter.v1` 对象，包含 `operation`、`category_id`、结构化 evidence、adapter reports、stage receipts、next actions 和 writes。它不能直接冒充 `find-book.result.v2` 或 legacy `find-book.v1` 类别结果。`legacy_v1_bridge()` 是显式桥接，保留 `source_contract_version`。

每个新增站点都有一个结构化 fixture，检查匹配 URL、作品 ID、章节入口与跨作品或错误 host 的拒绝边界、`unavailable` 回执以及 adapter.v1 JSON 可序列化。fixture 不含真实网页正文、图片字节或凭据。

## 请求和安全策略

`FetchPolicy` 明确区分网络、凭据、robots、请求次数、最小请求间隔、响应大小和 host allow-list。默认 fixture 使用 `FetchPolicy::offline()`。调用方控制 HTML 获取，parser 不读取凭据、缓存或图片。

除 JMComic 的正式 CLI 委托路径外，当前探针不请求图片、不执行脚本、不跟随下载链接、不写入文件。JMComic 委托只使用公开 API 所需的固定 argv 和临时无凭据配置，并把旧 CLI 的图片产物转成新项目 manifest。成人分级只记录来源字段，不能自动授权下载。年龄边界或来源不明时，外层应返回 `blocked`。

## 下载和导出范围

通用下载模块使用公开 HTTP client，支持超时、指数重试、全局限速、并发上限、取消标记、`.part` 原子落盘和已完成文件复用。每页检查 HTTP 状态、MIME、文件签名、文件大小、解码尺寸、SHA-256、页序、重复页和失败页，并写出 `manifest.json` 与 `completeness.json`。

CBZ、EPUB 和 PDF 导出均从完整 manifest 开始。EPUB 写出未压缩 `mimetype`、`container.xml`、OPF、spine、nav、封面和有序图片。PDF 写出可渲染的每页文档并保留页数回执。Readest 和 Koofr 仍未访问。probe-only 站点继续返回明确的 unavailable 回执，不能伪装成完整下载能力。

## lanyeeee 参考边界

`bilibili-manga-downloader`、`manhuagui-downloader`、`wnacg-downloader`、`hitomi-downloader` 和 `copymanga-downloader` 只用于概念、接口和风险调查。新项目没有复制它们的代码、站点 response structs、Tauri AppHandle、cookie、图片解密、下载队列或旧 `jmcomic-core`。

## clean-repo handoff

正式项目路径是 `/root/code/Yeats33/xxx-comic-cli`。它是 Orca 注册的独立 Git 根。根 workspace 只有两个 crate，旧 `jmcomic-downloader`、前端/UI、旧 workspace 文件、凭据、缓存和真实内容均不属于 tracked tree。fresh init、orphan/squash 导入和扫描命令见 `docs/clean-repo-handoff.md`。
