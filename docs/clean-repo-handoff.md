# clean-repo handoff

正式项目目录是 `/root/code/Yeats33/xxx-comic-cli`。它由 Orca 注册为独立项目，repo id 由 Orca 管理。`/root/orca/workspaces/*` 下的 staging worktree 和旧 `/root/orca/workspaces/jmcomic-downloader` 只作为参考，不能作为最终开发根。

## 根边界

```text
Cargo.toml
Cargo.lock
crates/xxx-comic-core/Cargo.toml
crates/xxx-comic-cli/Cargo.toml
README.md
DESIGN.md
SECURITY.md
docs/
fixtures/
```

根 Cargo workspace 只包含 `xxx-comic-core` 与 `xxx-comic-cli`。tracked tree 不得包含旧 `jmcomic-downloader` 历史依赖、旧 workspace 文件、前端/UI、`jmcomic-core` 源码、凭据、缓存、真实网页响应或真实漫画文件。

## 迁移方式

在需要导入另一个空 Git 仓库时，可用 fresh init。

```sh
cd /root/code/Yeats33/xxx-comic-cli
git init
git add Cargo.toml Cargo.lock crates README.md DESIGN.md SECURITY.md docs fixtures LICENSE .gitignore
git commit -m 'feat: independent xxx comic cli'
```

也可以在已有空仓库中用 orphan/squash 导入当前内容。

```sh
cd /root/code/Yeats33/xxx-comic-cli
git checkout --orphan clean-main
git rm -r --cached . 2>/dev/null || true
git add Cargo.toml Cargo.lock crates README.md DESIGN.md SECURITY.md docs fixtures LICENSE .gitignore
git commit -m 'feat: independent xxx comic cli'
```

这些步骤不会创建远端或推送。Orca 注册完成后，后续提交只应落在 `/root/code/Yeats33/xxx-comic-cli`。

## 验收扫描

```sh
cd /root/code/Yeats33/xxx-comic-cli
find . -path './.git' -prune -o -path './target' -prune -o -type f -print | sort
git ls-files | grep -E '(^|/)(jmcomic-downloader|frontend|src-tauri|node_modules|credentials|cookies|cache|real|downloads)(/|$)' && exit 1 || true
git ls-files | grep -E 'jmcomic-core|tauri|vite|library\.json' && exit 1 || true
grep -RInE 'Readest|Koofr|webdav|cookie|Authorization:' --exclude-dir=.git --exclude-dir=target . || true
RUSTUP_TOOLCHAIN=1.99.1 cargo metadata --format-version 1 --locked
RUSTUP_TOOLCHAIN=1.99.1 cargo tree --workspace --locked
```

最后两条命令证明 workspace 依赖和 crate 边界，扫描结果仍需人工确认没有凭据或真实内容。当前项目没有远端配置和推送动作。
