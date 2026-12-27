# xxx-comic-cli

`xxx-comic-cli` 是独立的站点无关漫画元数据 CLI。它把站点差异放入 adapter，把作品、版本、章节、页、资产、元数据、来源和请求策略放入 `xxx-comic-core`。

当前首批 registry 有七个适配器。HanimeOne 提供只读 HTML fixture 探针，JMComic 通过固定 argv 委托正式 `jmcomic-cli info <COMIC_ID> --json`、`search <KEYWORD> --json` 和 `download <COMIC_ID> --chapter <CHAPTER_ID>`，再生成新项目的 manifest。Bilibili Manga、Manhuagui、WNACG、Hitomi 和 CopyManga 都已经有独立的 live 站点定义、稳定 ID、host 规则、能力、默认 `FetchPolicy`、CLI 注册项和结构化 contract fixture。站点适配器负责 discovery 和受控搜索，通用 core 提供受控 HTTP、图片校验、manifest、断点恢复和 CBZ/EPUB/PDF 导出。

2026-12-27 的五站真实结果、上游实现对照和阻塞条件见 `docs/real-site-probe-2026-12-27.md`。WNACG 和 Hitomi 已完成真实 discovery、下载、verify 和三种导出。Bilibili、CopyManga 需要显式授权，Manhuagui 在复测时遇到连接超时。

## 安全和范围

- 默认 fixture 使用离线 `FetchPolicy`。`--url` 通过站点 adapter 路由到公开 HTTPS HTML/JSON 探针，`download --network` 才会请求图片资源。
- 离线 fixture 解析不请求图片字节。live adapter 不执行网页脚本，图片请求只由统一下载器发出，凭据只来自显式环境变量，不保存真实网页响应。
- 下载只接受用户明确给定的 `--output` 目录，默认离线运行。网络模式只使用公开 HTTPS、host allow-list 和显式配置提供的凭据。
- 本轮未访问 Readest 或 Koofr，也没有创建 Readest/Koofr 交接。
- HanimeOne 已验证一页真实下载和 CBZ 导出。JMComic 已使用旧项目正式 CLI 的公开 API 路由验证作品 12345，真实下载一页并完成 verify 和 CBZ 导出。旧 CLI 的配置只在 `/tmp/xxx-comic-jmcomic-*` 中生成，内容不含账号、Cookie 或凭据。
- `lanyeeee` 生态仓库只作为概念和接口调查参考，没有复制代码、响应结构或旧 `jmcomic-core`。

## 命令

```text
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- --help
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- --version
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- adapters
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter auto --query "作品名或作者" --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter wnacg --query "海贼王" --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- search --adapter wnacg --query sample --fixture fixtures/search/wnacg.json --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- discover --adapter hanimeone --fixture fixtures/hanimeone/11973.html --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- chapters --adapter hanimeone --fixture fixtures/hanimeone/11973.html --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- download --adapter hanimeone --fixture fixtures/hanimeone/11973.html --output /tmp/xxx-download --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- export --manifest /tmp/xxx-download/manifest.json --format cbz --output /tmp/xxx.cbz --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- verify --manifest /tmp/xxx-download/manifest.json --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- probe --adapter bilibili-manga --fixture fixtures/adapters/bilibili-manga.json --json
```

`--fixture` 对现有 HanimeOne 接受脱敏 HTML，对新增站点接受结构化 adapter-contract fixture。结构化 fixture 不包含真实漫画内容。`--url` 访问 adapter 允许的公开 HTTPS 页面，站点特有 parser 不执行网页脚本。需要账号或 Cookie 的上游步骤只能从显式环境变量读取。无法确认章节、图片入口或站点 host 时，输出带 URL、HTTP 状态和下一步能力的结构化 blocked 回执。

`search` 的 JSON 契约是 `xxx-comic.search.v1`。`--adapter auto` 会逐一查询七个注册适配器，单个站点的结果包含 `adapter`、原始 `query`、候选作品 ID、标题、别名、作者/画师、章节数、页数、图像宽高、分辨率、封面 URL 和来源 URL。未能确认公开搜索路由、搜索响应或授权边界的站点会保留 `status=blocked`、原因和证据，不生成空的伪候选。章节数、页数和图像尺寸只能来自搜索或详情响应，未知字段保持 `null`。`discover` 和 `info` JSON 也有同样的 `quality` 对象，供元数据级比较使用，不下载图片。

## 七站点状态

| 适配器 | registry 状态 | 当前能力 | 证据和边界 |
| --- | --- | --- | --- |
| `hanimeone` | `implemented` | title search、work、edition、metadata、visible chapter、asset locator、download、export | `fixtures/hanimeone/11973.html`，公开 URL 还会读取首个章节页并可下载一页 |
| `jmcomic` | `implemented` | title/author search、work/edition/chapter discovery、固定 argv 委托下载、manifest verify/export | `jmcomic-cli search --json` 返回候选 ID、标题和作者。默认优先使用正式 `/root/.local/lib/book-jmcomic/jmcomic-cli`，可用 `JMCOMIC_CLI` 覆盖。 |
| `bilibili-manga` | `implemented` | work-ID discovery、Twirp ComicDetail/GetImageIndex/ImageToken | 未验证公开标题/作者搜索路由，`search` 返回 blocked。需要完整 `XXX_COMIC_BILIBILI_COOKIE` 时才可访问受限作品 |
| `manhuagui` | `implemented` | HTML、LZ-String、packed chapter payload、`sl.e/sl.m` | 当前复测连接超时，初始无鉴权 query 的图片曾返回 404 |
| `wnacg` | `implemented` | public title/author HTML search、album HTML、gallery `imglist`、真实图片校验 | `search/?q=` 返回候选作品 ID 和标题。Work 362776 两页真实下载、verify 和导出成功 |
| `hitomi` | `implemented` | galleryinfo、gg.js、hash/CDN URL 构造 | 公共搜索 HTML 是需要脚本填充结果的 shell，`search` 返回 blocked。Gallery 4436244 两页真实下载、verify 和导出成功 |
| `copymanga` | `implemented` | public API search、API v3 comic2、分页章节、chapter2 | `api/v3/search/comic` 路由已验证，字段缺失保留未知。详情 API 仍可能 HTTP 210，需要官方客户端更新和显式 token |

CLI `adapters` 输出包含每个 ID、状态、能力、官方/候选 host、fixture URL、原因和默认 FetchPolicy。registry 是唯一运行时登记来源，README 不是能力登记。
人类可读的完整矩阵见 `docs/capability-matrix.md`。

## 契约和路由

适配器报告使用 `find-book.adapter.v1`，带有 `evidence`、`stage_receipts`、`next_actions`、`provenance` 和 `writes`。`ProbeReport::legacy_v1_bridge()` 明确把 adapter 报告桥接到旧类别边界，保留 `source_contract_version`。find-book v2 到 find-xxx-manga 的路由说明见 `docs/find-xxx-manga-routing.md`，外部技能入口仍是 `/root/.orca/bots/book/skills/find-xxx-manga/SKILL.md`。

## 独立仓库交接

当前项目路径是 `/root/code/Yeats33/xxx-comic-cli`，由 Orca 注册为独立项目。根 `Cargo.toml` 只声明 `xxx-comic-core` 和 `xxx-comic-cli`。它不依赖旧 `jmcomic-downloader` 的 workspace、前端/UI、缓存、凭据、真实漫画或旧 `jmcomic-core`。

clean-repo handoff 的可重复步骤和扫描命令见 `docs/clean-repo-handoff.md`。本项目不创建远端、不推送。导入到另一个空仓库时可使用 fresh init，或把当前 tracked tree 通过 orphan/squash 导入，之后重新运行同一组扫描和 Cargo 验收。
