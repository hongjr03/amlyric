# 歌词来源与零窗口预热验证

本轮解决的问题：客户端在播放时会把歌词响应用户不可见地取回并落盘，但只有在它自己的视图请求时才把 TTML 装进当前项。零窗口时没有任何视图，因此本程序此前只能显示封面。现在补了两层：客户端缓存兜底，以及仅在“无可见客户端窗口”时执行的隐形预热。结构化数据见 [lyrics-source.json](lyrics-source.json)。

## 证据

| 事项 | 结果 |
| --- | --- |
| 客户端抓取与安装分离 | `1598246571` 的原生 TTML 为空 90 秒，而其响应已在开播后数秒写入缓存 |
| 缓存与原生是同一资产 | `1443236067` 两者 TTML 逐字节相同 |
| 缓存身份可精确匹配 | 47 份响应中 `id` 与 `playParams.catalogId` 全部相等（47/47） |
| 零窗口不会自己抓取 | `1585648498` 播放 90 秒期间缓存目录没有新文件，该曲也没有资产 |
| 隐藏窗口可被 UIA 操作 | 主窗口 `visible=false` 时 UIA 树完整，含 `LyricsToggleButton`（TogglePattern） |
| 预热确实装入歌词 | Off→On 后约 8 秒出现 `80 行 / 644 时间单元 / Word`，缓存同时写入新响应 |
| 切回不丢歌词 | 再切 Off 后原生 TTML 仍为 80 行 |
| 不抢焦点 | 切换前后前台窗口句柄全程不变 |
| 零窗口下自动生效 | 换成 `1538913624` 后数秒内自动出现 23 行原生 TTML，缓存新写入 `16:58:23`，开关最终为 Off、主窗口仍隐藏 |

## 代码路径

- `crates/playback/src/cache.rs`：只读客户端 WinINet 缓存。仅当已验证包通过时读取；`catalogId`（缺失时退回 `id`）与原生 AdamId 全等；单文件 ≤1 MiB、≤64 桶、≤512 文件；`ttmlLocalizations` 必须以 `<` 开头并交给正式解析器；同资源多副本取最新。每首歌密集重试 5 次（0/2/5/10/20 秒）后改为每 15 秒一次，且只读取上次之后新写入的文件。
- `crates/playback/src/warm.rs`：只在客户端没有可见窗口时运行；定位隐藏主窗口（`WinUIDesktopWin32WindowClass` + 标题）与 `LyricsToggleButton`；状态为 Off 才切换；等待最多 7 秒，期间每 300 ms 检查窗口是否被用户恢复；仅当状态仍为 On 时切回；每项最多两次尝试。不激活窗口、不注入、不写目标内存、不联网、不接触凭据。
- `Snapshot::lyric_source`：`native` 或 `client_cache`，`status` 输出可见，便于区分来源。

## 自动检查

`cargo fmt --all --check`、`cargo test --workspace --locked --all-targets`、严格 workspace Clippy 与 release 构建通过。共 **68 项单元测试 + 3 项真实子进程测试通过，6 项桌面/实时检查默认忽略**。缓存读取新增 5 项单测：精确身份、缺失 catalogId 回退、拒绝非法类型/载荷/超大文件、同资源取最新、按写入时间过滤；另有 3 项覆盖重试节奏与晚到资产。

可选实测（只输出计数，不含歌词正文）：

```powershell
$env:AMLYRIC_TEST_ADAM_ID = "1598246571"
cargo test --locked -p amlyric-playback cache::tests::cached_asset_probe -- --ignored --nocapture
```

## 边界

可见客户端窗口存在时不预热（避免面板可见变化），此时按客户端自身行为显示。客户端完全退出、自动化标识或窗口形态变化、包哈希不再匹配时，预热静默跳过，仅显示封面。缓存清理、桶变化或单首歌词超过 1 MiB 时同样按未命中处理。以上结论来自短时实测，不构成长期稳定性或所有客户端版本的保证。
