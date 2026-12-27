# 五站公开入口复核记录

本记录对应 2026 年 12 月 27 日的公开 HTTPS 探测。探测使用 `xxx-comic-cli/0.1` 用户代理，未发送 Cookie、Authorization、access key 或其他凭据，未执行网页脚本，也未访问 Readest 或 Koofr。

## Bilibili Manga

- 入口 `https://manga.bilibili.com/detail/mc12345` 返回 HTTP 200 的 JavaScript shell。
- 静态响应只有漫画站点的 detail bundle，没有作品标题、章节列表或图片 locator。
- 官方 `ComicDetail` 请求需要 `ultra_sign` 请求签名。`GetImageIndex` 的公开接口契约还列出 Cookie 或 app `access_key` 认证方式。
- 适配器没有生成签名，也没有读取凭据，因此 discovery、info、chapters 和下载保持 blocked。

## Manhuagui

- 入口 `https://www.manhuagui.com/comic/12345/` 返回 HTTP 200，并显示作品标题和 61 页边界。
- 章节响应把图片 locator 放在混淆的 `eval` payload 中。
- 作品页页脚明确禁止任何形式的下载。适配器没有执行 payload，也没有根据混淆数据推导图片地址。
- 下载、manifest、verify 和 export 保持 blocked。

## WNACG

- 入口 `https://www.wnacg.com/photos-index-aid-12345.html` 返回 HTTP 200，作品页显示 19 页，并链接到 reader 和 item 页面。
- item 页面 `https://www.wnacg.com/photos-item-aid-12345.html` 返回静态文本，其中的图片地址位于 inline `mReader.initData(...)` 脚本参数中。
- 作品和 reader 响应没有明确的成人或年龄声明。适配器不执行或解释页面脚本，因此不把这些地址作为合规下载入口。
- 下载、manifest、verify 和 export 保持 blocked。

## Hitomi

- 入口 `https://hitomi.la/galleries/12345.html` 返回 HTTP 200 的空 gallery shell。
- shell 引用 `/galleries/<id>.js`，metadata 和图片 locator 由网页脚本填充。
- 静态响应没有明确的成人或年龄声明。适配器没有加载 gallery 脚本，也没有自行推导 CDN hash 或图片地址。
- discovery、info、chapters、下载、manifest、verify 和 export 保持 blocked。

## CopyManga

- `https://www.copymanga.tv/` 的 DNS 解析失败。
- `https://www.copymanga.site/` 的 TLS 证书校验失败。适配器没有忽略 TLS 错误。
- 可达的 `https://copy20.com/api/v3/search/comic?platform=3&limit=5&offset=0&q=鬼灭之刃` 返回 HTTP 200，但结果为空。
- `https://copy20.com/api/v3/h5/homeIndex?platform=3` 和 `https://copy20.com/api/v3/comics?platform=3&limit=5&offset=0` 返回服务器升级页，未得到作品、章节或图片 contract。
- copy20.com 没有被当作已确认的官方站点 host 注册，避免把未确认的镜像或替代域名当作官方来源。
- discovery、info、chapters、下载、manifest、verify 和 export 保持 blocked。

## 结论

五站均保留 blocked 证据，没有伪造 success。当前分支没有新增真实图片、manifest 或导出文件。
