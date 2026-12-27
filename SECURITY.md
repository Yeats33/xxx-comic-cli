# 安全边界

- `--fixture` 使用离线 contract fixture。 `--url` 只在调用者显式传入时访问公开 HTTPS，`download` 还必须显式传入 `--network`。
- live adapter 使用站点 allow-list、HTTPS、超时、请求总数、限速、重试、响应大小、图片签名和尺寸校验。重定向不能降级到 HTTP 或越过允许 host。
- 站点 adapter 不执行网页 JavaScript。Manhuagui 的 LZ-String 和打包字典、WNACG 的 `imglist` 对象、Hitomi 的 `galleryinfo` 与 `gg.js` 都按受限字符串和 JSON 解析。
- Bilibili Cookie 只能通过 `XXX_COMIC_BILIBILI_COOKIE` 显式提供。CopyManga token 只能通过 `XXX_COMIC_COPYMANGA_TOKEN` 显式提供。CopyManga API 和图片 host override 只能通过 `XXX_COMIC_COPYMANGA_API_HOST` 与 `XXX_COMIC_COPYMANGA_IMAGE_HOST` 显式提供。代码不含秘密。
- Manhuagui 的图片鉴权 `sl.e/sl.m` 只保留在请求内存中，报告、manifest 和普通日志会移除 URL query。WNACG 图片 `verify` query 同样只用于请求。
- `--output` 必须由调用者显式指定。真实图片、manifest、CBZ、EPUB、PDF、响应缓存和凭据只放 `/tmp`。仓库不会访问 Readest 或 Koofr。
- 导出只接受完整 manifest。CBZ、EPUB 和 PDF 都包含已校验图片，PDF 会把每页转为 RGB JPEG 后嵌入 PDF。
