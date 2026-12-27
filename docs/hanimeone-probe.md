# HanimeOne 公开页面探针记录

日期：2026-12-27。该记录只保存脱敏的结论，不保存网页正文、图片、Cookie、缓存或临时响应。

## 访问边界

- `https://hanimeone.me/robots.txt` 实测返回 HTTP 200，内容为 `User-agent: *` 和空的 `Disallow`。
- `https://hanimeone.me/comic/11973` 实测只请求一次，返回 HTTP 200，`content-type: text/html; charset=UTF-8`，响应约 55,778 字节。
- 使用的客户端标识为 `xxx-comic-cli/0.1 (metadata probe; contact unavailable)`。
- 未请求图片 host、章节页面、下载链接或第三方链接。未发送凭据，未保存 Cookie。

## 实测字段

- canonical：作品 URL `/comic/11973`
- 作品编号：`11973`
- 标题：页面 `og:title` 提供 `[真珠貝 (武田弘光)] 向日葵ハ夜ニ咲ク [中国翻訳] [DL版]`
- 分级：页面 `meta name=rating` 为 `adult`
- 章节/图片入口：页面列出 `/comic/11973/1` 至 `/comic/11973/50`
- 可见图片入口：页面列出 50 个缩略图 `data-srcset` locator。图片字节未请求，因此尺寸、格式和可读性未验证。

## 代码验证

- 已将真实响应仅保留在工作区外的临时路径，并通过 CLI parser 只读重放。重放得到 `status=succeeded`、`work_id=hanimeone:11973`、50 个章节入口、50 个资产 locator，`writes.performed=false`。
- 仓库内 fixture 是人工脱敏的 2 入口 HTML，资产 host 使用 `cdn.invalid`。fixture 只验证结构解析和离线隔离，不证明真实页面当前仍保持同样结构。
- 公开探针结果属于实测，fixture 结果属于离线测试。真实图片请求、下载、导出、Readest 导入和 Koofr 写入尚未验证且本轮禁止执行。

## 失败与回退

若 canonical、作品编号或章节入口缺失，adapter 返回 `partial` 并保留错误字段。若站点拒绝访问、robots 禁止或 HTML 结构不可解析，调用方应返回 `unavailable` 或 `failed`，不改用未确认的站点，也不启动下载。
