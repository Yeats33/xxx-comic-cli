# xxx-comic-cli

`xxx-comic-cli` 是独立的站点无关漫画元数据 CLI。它把站点差异放入 adapter，把作品、版本、章节、页、资产、元数据、来源和请求策略放入 `xxx-comic-core`。

当前首批 registry 有七个适配器。HanimeOne 提供只读 HTML fixture 探针，JMComic 通过固定 argv 委托正式 `jmcomic-cli info <COMIC_ID> --json` 和 `download <COMIC_ID> --chapter <CHAPTER_ID>`，再生成新项目的 manifest。Bilibili Manga、Manhuagui、WNACG、Hitomi 和 CopyManga 都已经有独立的站点定义、稳定 ID、host 规则、能力、默认 `FetchPolicy`、CLI 注册项、结构化 contract fixture 和 probe-only 回执。站点适配器负责 discovery，通用 core 提供受控 HTTP、图片校验、manifest、断点恢复和 CBZ/EPUB/PDF 导出。

2026-12-27 的五站公开入口复核记录在 `docs/real-site-probe-2026-12-27.md`。五站均保留 blocked 证据，没有把需要凭据、脚本执行、TLS 忽略、未确认镜像或站点禁止下载的路径报告为 success。

## 安全和范围

- 默认 fixture 使用离线 `FetchPolicy`。`--url` 通过站点 adapter 路由到公开 HTTPS HTML/JSON 探针，`download --network` 才会请求图片资源。
- 适配器不请求图片字节，不执行网页脚本，不使用凭据，不保存真实网页响应。
- 下载只接受用户明确给定的 `--output` 目录，默认离线运行。网络模式只使用公开 HTTP、host allow-list 和无凭据请求。
- 本轮未访问 Readest 或 Koofr，也没有创建 Readest/Koofr 交接。
- HanimeOne 已验证一页真实下载和 CBZ 导出。JMComic 已使用旧项目正式 CLI 的公开 API 路由验证作品 12345，真实下载一页并完成 verify 和 CBZ 导出。旧 CLI 的配置只在 `/tmp/xxx-comic-jmcomic-*` 中生成，内容不含账号、Cookie 或凭据。
- `lanyeeee` 生态仓库只作为概念和接口调查参考，没有复制代码、响应结构或旧 `jmcomic-core`。

## 命令

```text
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- --help
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- --version
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- adapters
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- discover --adapter hanimeone --fixture fixtures/hanimeone/11973.html --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- chapters --adapter hanimeone --fixture fixtures/hanimeone/11973.html --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- download --adapter hanimeone --fixture fixtures/hanimeone/11973.html --output /tmp/xxx-download --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- export --manifest /tmp/xxx-download/manifest.json --format cbz --output /tmp/xxx.cbz --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- verify --manifest /tmp/xxx-download/manifest.json --json
RUSTUP_TOOLCHAIN=1.99.1 cargo run -p xxx-comic-cli -- probe --adapter bilibili-manga --fixture fixtures/adapters/bilibili-manga.json --json
```

`--fixture` 对现有 HanimeOne 接受脱敏 HTML，对新增站点接受结构化 adapter-contract fixture。结构化 fixture 不包含真实漫画内容。`--url` 只访问 adapter 允许的公开 HTTPS 页面，不执行脚本、不读取 Cookie 或凭据。无法确认章节、图片入口、年龄边界或站点 host 时，输出带 URL、HTTP 状态和下一步能力的结构化 blocked 回执。

## 七站点状态

| 适配器 | registry 状态 | 当前能力 | 证据和边界 |
| --- | --- | --- | --- |
| `hanimeone` | `implemented` | work、edition、metadata、visible chapter、asset locator、download、export | `fixtures/hanimeone/11973.html`，公开 URL 还会读取首个章节页并可下载一页 |
| `jmcomic` | `implemented` | work/edition/chapter discovery、固定 argv 委托下载、manifest verify/export | `JMCOMIC_CLI`、`JMCOMIC_API_DOMAIN`，默认不读取用户配置 |
| `bilibili-manga` | `probe-only` | work ID 和 URL/chapter boundary | 2026-12-27 HTTP 200 静态壳要求 JavaScript，未取得章节或图片 JSON |
| `manhuagui` | `probe-only` | work ID 和 URL/chapter boundary | 作品/章节 HTTP 200，但图片在 obfuscated eval 中，且页面禁止下载 |
| `wnacg` | `probe-only` | work ID 和 URL/chapter boundary | 作品、阅读和 item HTML 可达，但图片 URL 在 inline `mReader.initData` 脚本中，作品没有明确成人/年龄字段 |
| `hitomi` | `probe-only` | gallery ID 和 URL boundary | HTTP 200 空 gallery shell，依赖 `/galleries/<id>.js`，没有静态年龄边界 |
| `copymanga` | `probe-only` | slug work ID 和 URL/chapter boundary | `.tv` DNS 失败，`.site` TLS 校验失败，copy20.com API 返回空结果或服务器升级页，未接受未确认镜像 |

CLI `adapters` 输出包含每个 ID、状态、能力、官方/候选 host、fixture URL、原因和默认 FetchPolicy。registry 是唯一运行时登记来源，README 不是能力登记。
人类可读的完整矩阵见 `docs/capability-matrix.md`。

## 契约和路由

适配器报告使用 `find-book.adapter.v1`，带有 `evidence`、`stage_receipts`、`next_actions`、`provenance` 和 `writes`。`ProbeReport::legacy_v1_bridge()` 明确把 adapter 报告桥接到旧类别边界，保留 `source_contract_version`。find-book v2 到 find-xxx-manga 的路由说明见 `docs/find-xxx-manga-routing.md`，外部技能入口仍是 `/root/.orca/bots/book/skills/find-xxx-manga/SKILL.md`。

## 独立仓库交接

当前项目路径是 `/root/code/Yeats33/xxx-comic-cli`，由 Orca 注册为独立项目。根 `Cargo.toml` 只声明 `xxx-comic-core` 和 `xxx-comic-cli`。它不依赖旧 `jmcomic-downloader` 的 workspace、前端/UI、缓存、凭据、真实漫画或旧 `jmcomic-core`。

clean-repo handoff 的可重复步骤和扫描命令见 `docs/clean-repo-handoff.md`。本项目不创建远端、不推送。导入到另一个空仓库时可使用 fresh init，或把当前 tracked tree 通过 orphan/squash 导入，之后重新运行同一组扫描和 Cargo 验收。
