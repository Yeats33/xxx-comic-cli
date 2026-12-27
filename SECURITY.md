# 安全边界

- 默认 CLI 只读离线 fixture，`--url` 不发起网络请求。
- 适配器只解析脱敏 HTML 或结构化 contract fixture，不请求图片字节，不执行网页脚本，不跟随下载链接。
- 不接受、不读取、不提交凭据、Cookie、缓存、网页临时响应或真实漫画文件。
- `FetchPolicy` 要求显式网络、robots、host、请求次数、间隔和响应大小约束。当前 fixture 探针使用离线策略。
- `writes.performed` 在当前探针中始终为 `false`。
- `ReadestInbox` 只是未来导出目标枚举，不代表当前存在导入能力。当前未访问 Readest 或 Koofr。
- 成人分级是来源元数据，不能代替外层成人内容边界判断。风险不明时停止并返回 `blocked`。
- 新增五个站点是 `probe-only`。它们只生成 URL/ID 边界和 `unavailable` 回执，不能启动下载、导出或图片请求。
- lanyeeee 参考仓库只提供概念和接口参考。它们的代码、凭据、缓存、站点响应和真实内容没有进入本项目。
