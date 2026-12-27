# 79c0252 独立审查报告

审查对象是 `79c0252`，审查 worktree 为 `xxx-comic-cli-review-4d1072e`。原实现 worktree 未修改，也没有访问 Readest、Koofr、真实网页、真实漫画图片或远端。

## 结论摘要

不建议把 `79c0252` 直接迁移到新远端。审查 worktree 在 `398f5a3` 之上完成了高优先级契约与 JMComic 边界修复，最新修复 commit 见文件末尾。

根 workspace 和依赖边界达到基础工程要求。核心模型可以序列化，并能表达带部分结果的报告，但 `ProbeReport` 的 `contract_version` 与当前 `find-book` / `find-xxx-manga` Skill 契约不一致，报告字段也不足以作为类别层交付对象。HanimeOne 原实现会把页面中的任意 canonical、跨 host 章节入口以及 `javascript:`、`file:` 或未拆分的 `data-srcset` 原样交给调用方。JMComic 原实现没有复制旧 `jmcomic-core`，但只生成“请调用 jmcomic-cli”的文字限制，没有真正的正式 CLI 调用边界或可验证执行回执。

我在审查 worktree 提交了最小修复 `398f5a3`，并在其上提交了契约、状态、provenance 和 JMComic executor 修复。该修复收紧 HanimeOne URL 和 asset locator 边界，拒绝跨作品章节和非 HTTP(S) locator，拆取第一个 srcset URL 候选，收紧明显伪造的 JMComic host 匹配，并让 CLI 的 fixture 误配、探针失败、缺少参数和禁用网络都能在 `--json` 下返回结构化错误报告。该修复没有解决契约迁移和 JMComic 正式 CLI 执行问题，因此不能把 `398f5a3` 视为可直接发布的完整替代品。

## 四层验收

### 第一层，workspace 与依赖边界

结论为通过。

- 根 `Cargo.toml` 的 workspace members 只有 `xxx-comic-core` 与 `xxx-comic-cli`。
- core 只有 `regex`、`serde`、`serde_json`、`thiserror`。
- CLI 只有 `clap`、`serde_json` 和本地 core 依赖。
- `cargo metadata` 与 `cargo tree` 没有 Tauri、Vite、Vue、前端包或 `jmcomic-core` 依赖。
- 提交树中没有 `src-tauri`、`src` 前端目录、`package.json`、`pnpm-lock.yaml` 或旧 `jmcomic-core` 源码。
- `git diff --check` 与 `git show --check 79c0252` 没有发现空白错误。

这里仍有一个迁移注意点。提交历史来自旧仓库，若建立新远端，应该使用 fresh init、orphan 或 squash 的方式导入干净源码，避免把旧历史误认为新工程依赖。

### 第二层，模型、部分成功与 JSON 交付

结论为不通过，严重度为高。

`Work`、`Edition`、`Chapter`、`Page`、`Asset`、`Metadata`、`Provenance`、`AdapterCapability`、`FetchPolicy`、`DownloadPlan` 与 `ExportTarget` 都实现了 serde 序列化。`ProbeReport` 也能携带 `work`、`edition`、`limitations`、`errors` 和 `writes`，因此离线 fixture 的成功结果和部分结果可以被序列化。

阻断点如下。

1. `ProbeReport::empty` 固定产生 `contract_version = "find-book.v1"`。当前 `find-book/SKILL.md` 已将入口和类别对象拆分为 `find-book.request.v2`、`find-book.dispatch.v2`、`find-book.result.v2`、`find-book.summary.v2`，适配器使用 `find-book.adapter.v1`。项目报告既不是 adapter v1，也不是 result v2。
2. 项目报告缺少 `request_id`、`category_id`、`operation`、`items`、结构化 `evidence`、`adapter_reports`、`next_actions` 和 `stage_receipts`。它不能直接作为 `find-book.result.v2` 或 `find-xxx-manga` 的类别结果交付。
3. `ProbeStatus` 没有 `not_found`，而 `find-xxx-manga` 的类别输出要求包含 `not_found`。缺少章节时项目返回 `partial`，这可以表达解析不完整，但无法表达已核对范围内明确没有匹配项。
4. CLI 原实现中 `probe_html` 返回错误时直接退出，`--json` 也没有 JSON 错误对象。调用方无法稳定区分解析失败、URL 不支持或其他错误。该项已在 `398f5a3` 处理，但错误报告仍沿用项目现有的非标准 ProbeReport 形状。
5. `Page` 和 `Asset` 没有自己的 provenance。章节证据可以间接覆盖页面和 asset，但模型无法逐项指出 locator 的来源。`DownloadPlan` 也没有对 `writes_allowed`、offline policy、export target 和授权状态的构造约束，调用方可以构造语义互相冲突的计划。

成人 rating 在原实现中被保留在 `Metadata.fields["rating"]`，Work、Edition 和 Chapter 的 provenance 也保存了 evidence。这个保存动作本身存在，但 report 顶层只写入 `source:hanimeone-public-html`，没有结构化地把 rating 字段和证据关联起来。

### 第三层，HanimeOne 与 JMComic adapter 边界

结论为原提交不通过，修复提交后为部分通过。

#### HanimeOne 原提交的高置信度问题

`matches_url` 只校验调用方传入的 source URL。HTML 内解析出的 canonical、chapter entry URL 和 asset locator 没有相同边界检查。

- canonical 可以来自任意 host，并被写进 provenance.source_url。
- chapter regex 可以接受 `https://other.example/comic/11973/1`，也可以接受 `javascript:alert(1)/comic/777/2`。
- asset 可以是 `javascript:`、`file:` 或 `data-srcset` 的完整逗号字符串。
- chapter URL 没有约束必须属于 source work id。
- `FetchPolicy.allowed_hosts` 没有参与 locator 的校验。

我用脱敏的临时 HTML 复现了上述行为。原实现会输出 evil canonical、跨 host chapter 和危险 locator。`398f5a3` 现在会把 canonical 回退到 source URL，跳过跨作品或跨 host chapter，只接受 HTTP(S) locator，拆取第一个 srcset 候选，并把拒绝原因写入 `errors`，状态降为 `partial`。

原实现还将每个可见 `/comic/{id}/{n}` 入口建模为只有一页和一个图片 locator 的 chapter。这个限制在报告中有说明，不能视为完整章节或已验证图片数量。HTML 解析使用正则且只覆盖少量属性顺序和实体形式，页面结构轻微变化就可能漏字段，属于中等严重度的健壮性缺口。

成人分级字段没有被当作自动下载授权，这一点符合文档边界。年龄或内容边界不明时，当前 adapter 本身不会返回 `blocked`，而是把 rating 作为普通 metadata 字符串交给外层。要满足 `find-xxx-manga` 的成人边界契约，外层仍需显式完成 blocked 判断并保留结构化证据。

#### JMComic 原提交的问题

原实现没有复制旧 `jmcomic-core`，没有引入旧路径依赖，这一点通过。它也没有请求 HTML 或图片，能力列表只声明 `DelegateToExistingCli`。

但 `JmcomicAdapter::probe_html` 只解析 URL 中的数字并生成一份限制文字。`executable` 是可任意设置的字符串，没有命令参数、退出码、输入输出摘要、授权状态或执行回执，也没有实际调用正式 `jmcomic-cli`。因此它是一个委托声明，不是已验证的正式 CLI 边界。

原 URL matcher 通过 host 子串匹配，`notjmcomic.example` 或 `evil18comic.example` 这类 host 可能被接受，且路径数字没有完整边界。`398f5a3` 收紧了明显的子串伪造和路径尾部匹配，但仍未实现真正的正式 CLI 执行和 adapter report。

### 第四层，Skill 路由与命令验收

结论为不通过，严重度为高。

当前 `find-book/SKILL.md` 的主契约是 v2。它明确要求入口生成 request、dispatch、result 和 summary 四类对象，并说明成人漫画的已确认链路是 `find-book -> find-xxx-manga -> jmcomic-cli`。`find-xxx-manga/SKILL.md` 仍使用 `find-book.v1` 作为类别输入和输出，`find-book` 的 Python contract script 通过 `legacy_v1_bridge` 记录这个兼容桥。

Skill 自身的 42 个 Python contract/import gate 测试全部通过，说明 Skill 内部的 v2 到成人漫画 legacy v1 bridge 是自洽的。项目没有实现这个 bridge，也没有生成 Skill 要求的类别输入或类别输出。项目把适配器探针报告直接命名为 `find-book.v1`，会让调用方误以为它是类别层对象，实际字段却不满足任一 Skill 输出契约。

CLI 验收结果如下。

- `--help` 通过。
- `--version` 输出 `xxx-comic-cli 0.1.0`，通过。
- `adapters` 通过。
- HanimeOne 脱敏 fixture JSON probe 通过，状态为 `succeeded`，2 个 chapter，rating 为 `adult`，writes 为 false。
- 原提交的 JMComic fixture probe 失败，因为 fixture 分支硬编码 Hanime URL。`398f5a3` 使 JMComic fixture 返回 `partial`，work id 为 `jmcomic:12345`。
- 原提交的 `--json` probe 错误路径不是 JSON。`398f5a3` 已覆盖错误读取、禁用网络、缺少参数和 adapter probe error 的 JSON 返回。
- `find-book` Skill 目录的 42 个 Python 测试通过。

## 测试证据

默认 `stable-x86_64-unknown-linux-gnu` toolchain 在当前环境损坏，`rustc -vV` 报告该 toolchain 不适用。未显式指定 toolchain 的 cargo test、metadata 和 tree 因此失败，cargo fmt 也无法启动默认 rustfmt。使用环境中已安装且可用的 `1.99.1` 重新运行后，结果如下。

```text
RUSTUP_TOOLCHAIN=1.99.1 cargo fmt --all -- --check       PASS
RUSTUP_TOOLCHAIN=1.99.1 cargo test --workspace --all-targets --locked  PASS
RUSTUP_TOOLCHAIN=1.99.1 cargo metadata --format-version 1 --locked  PASS
RUSTUP_TOOLCHAIN=1.99.1 cargo tree --workspace --locked               PASS
```

最新修复后 workspace 测试为 8 个测试全部通过，其中包括 Hanime locator、malformed HTML、adapter contract、JMComic fixed argv、fake executor 成功失败和未授权禁止执行测试。修复前的原提交测试为 2 个测试全部通过，但没有覆盖上述恶意 HTML、错误 JSON、JMComic fixture 路由和 Skill 契约。

## 缓存、凭据、正文和图片扫描

- tracked tree 中没有 `target`、缓存目录、Cookie、credentials、`.env`、真实图片、EPUB、CBZ 或 PDF 文件。
- 两个 fixture 是短小的人工脱敏 HTML，图片 host 使用 `cdn.invalid`。
- 没有提交真实网页正文或图片字节。
- `docs/hanimeone-probe.md` 保留了脱敏后的探针结论、URL、标题和字段摘要。这些是审查记录，不是网页正文。
- 本轮没有访问真实网页，没有下载图片，没有访问 Readest 或 Koofr，也没有执行导出或书库写入。

## 未验证项

未验证真实页面当前的 HTML 结构、robots 结果、章节阅读器页数、图片可读性、成人内容年龄边界、JMComic CLI 的实际版本和执行回执、EPUB/CBZ/PDF 导出、Readest 交接与 Koofr 写入。这些项目受本次任务的禁止访问范围约束，不能作为通过证据。

## 迁移建议

不建议直接迁移 `79c0252`。

`398f5a3` 可以作为本次审查产生的最小安全修复提交。迁移前至少还需要单独完成以下工作。

1. 选定 v2 入口与类别契约，或者明确把 adapter probe 作为独立对象。不要继续把 `find-book.v1` 同时用于 adapter report 和类别 report。
2. 让 adapter report 或类别结果具备 request id、category、operation、结构化 evidence、adapter report、stage receipt、next actions 和完整 status 枚举。
3. 实现 `find-book -> find-xxx-manga -> jmcomic-cli` 的实际 bridge，并记录正式 CLI 入口、版本、退出码、授权和未访问范围。
4. 为 Page、Asset、DownloadPlan 和成人 rating 增加可追溯的字段约束或构造校验。
5. 为 HTML attribute 顺序、实体、srcset、跨作品链接和 malformed URL 增加离线回归 fixture。



## 续审与新增修复（基于 398f5a3）

### 契约边界

`ProbeReport` 现在固定使用 `find-book.adapter.v1`，并具有明确的 `operation`（默认 `probe_html`）和 `category_id`。顶层 evidence 使用结构化对象，报告还包含 `adapter_reports`、`stage_receipts`、`next_actions` 与 writes receipt。`ProbeReport::legacy_v1_bridge()` 是唯一把 adapter payload 转成 `find-book.v1` 类别对象的显式外层转换，转换结果带 `source_contract_version`。因此 adapter probe 不再伪装成 category result。`ProbeStatus::NotFound` 已加入，Hanime 无匹配条目且没有解析错误时使用它。

### JMComic 正式 CLI 委托

新增 `JmcomicCommand` 固定 argv 构造、executable 非空及控制字符校验、`JmcomicExecutor` 注入式执行器、`CommandOutput`、授权标志和结构化 `AdapterExecutionReport`。`probe_html` 只生成 partial 委托报告，绝不执行命令。只有显式调用 `delegate_info` 且 `authorized=true` 才会调用 executor，回执记录 exit code、stdout/stderr 截断摘要、授权、未访问章节/assets/downloads/exports 范围和 writes 状态。默认 executor 为 disabled，测试 fake 不接触网络或下载。

### 模型与证据

Page 和 Asset 现在各自携带 provenance。Hanime 的 adult rating 仍位于 metadata fields，同时顶层及 Work/Edition/Chapter/Page/Asset provenance 的 evidence 明确声明 `rating` 与 `rating_provenance` 字段支持。rating 不会自动授予下载授权。完整 DownloadPlan 执行、下载器、CBZ/EPUB/PDF 导出、Readest/Koofr 交接和真实站点请求仍未实现，原因是本轮要求保持 probe 默认无副作用且禁止访问这些外部目标。该边界已记录在 DESIGN.md，不留无边界 TODO。

### 新增测试与验证

- `RUSTUP_TOOLCHAIN=1.99.1 cargo fmt --all -- --check` 通过。
- `RUSTUP_TOOLCHAIN=1.99.1 cargo test --workspace --all-targets --locked` 通过，8 tests。
- `RUSTUP_TOOLCHAIN=1.99.1 cargo metadata --format-version 1 --locked` 通过。
- `RUSTUP_TOOLCHAIN=1.99.1 cargo tree --workspace --locked` 通过。
- CLI `--help`、`--version`、`adapters`、Hanime fixture JSON probe、JMComic fixture JSON probe 均通过。两份 JSON 都能由 serde/json parser 解析，并含 `find-book.adapter.v1`、operation 和 stage_receipts。
- find-book Skill Python contract tests 仍为 42 tests 通过。
- malformed Hanime HTML、恶意 locator、adapter/legacy contract、JMComic fake success/failure/unauthorized/default no-side-effect 均有离线回归测试。

### 迁移结论

`79c0252` 不能直接迁移。若迁移包含本审查修复，应迁移 `398f5a3` 之后的新 commit。最新修复提交前不包含真实网页、真实漫画图片、凭据、缓存、Readest/Koofr 数据或远端配置。默认 stable toolchain 在环境中损坏，因此所有 Rust 验证显式使用 Rust `1.99.1`，这是测试证据的环境限制。
