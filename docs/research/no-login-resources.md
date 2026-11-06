# 无需额外登录的资源路径：后续研究

> 后续实现已完成：独立登录/接口链路已移除，当前 TTML 与验证过的本地封面接入正式程序，见[客户端资源验证](../validation/client-resources.md)。下文保留研究时的结论，“尚未接入”描述的是当时状态。

目标是用户在 Apple Music Windows 客户端已经登录并能播放后，直接启动 amlyric；不要求再做一次网页登录。本轮新增颜色研究和只读资源实测，**没有把客户端磁盘缓存或原生 Artwork 接入正式资源管线**。

## 正式歌词管线已能免 amlyric 登录工作

[no_login_audit.py](../../examples/no_login_audit.py) 调用已有 exe 的正式 `status`，为子进程设置全新的 `%LOCALAPPDATA%` 临时目录，不放入 `session.bin` 或 amlyric 歌词缓存；实际用户的数据目录不动。子进程只输出已有 CLI 的身份、状态、行数和精度，不打开悬浮窗、不控制播放。Apple Music 自己仍使用用户现有登录状态。

```powershell
python examples/no_login_audit.py --seconds 8 --output docs/research/no-login-status.json
```

保存的[正式状态实测](no-login-status.json)为歌曲 `1794842588`、队列 `23680`，取得 **30 行 Line 歌词、0 个逐字单元**，没有创建 amlyric 会话或自己的歌词缓存。更早同轮的六秒临时目录实测曾取得歌曲 `6763657128`、队列 `23559` 的 Word 歌词（43 行、227 个逐字单元）；该早期观察仅保留在会话记录，未当作本文件对应 JSON 的内容。

代码证据是 `playback/pipeline.rs::initialize` 先接纳当前项 `native_lyrics`；`begin_request` 在缺少 session 时返回现有 ready 资产。既不会强制登录后才显示，也不会凭空为 Line 创建词时间。`status` 不加载封面，因此这个实测不证明封面已免登录。

脚本同时清空了子进程 PATH，但 **Windows 仍可能从系统目录解析 curl**；清空 PATH 不能作为阻断网络的证据。本次不是离线或抓包验证。无 session 时不会进入歌词 HTTP 请求的结论来自现有代码路径，不依赖 PATH。没有读取、导出或移植 Apple Music 的凭证。

## 磁盘歌词能复用，但未必比内存更完整

[后续缓存审计](client-cache-followup.json)在另一首自然播放的歌曲 `1833625058`、队列 `23462` 上只发现 4 份缓存响应，而上轮有 15 份。样本集合会自然变化，不能把数量差异解释成确定的淘汰策略。

当前项精确匹配 `AC/INetCache/SRRZGCGV/syllable-lyrics[2].json`：资源 ID 和 `playParams.catalogId` 为 `1833625058`，TTML 与原生当前项的 SHA-256 完全相同（`51b9d65faef11d73e37a6ca15d3f24442f4501612712b0dd775013077b097d28`），18 段，**没有逐字 span**。接口名含 `syllable-lyrics` 并不保证资源就是 Word；正式解析仍必须看真实时间结构。

还有一个身份陷阱：本样本 `playParams.id` 为 **`AP_1483589470`**，其数字部分也与原生/资源/catalog ID 不同。因此不仅不能拿 `AP_` 字符串原样作为 AdamId，也不能删前缀后就认为是当前歌曲。必须使用已经证明对应的资源身份，不能用其它 playParams 字段替代。

这个响应仍没有显式 storefront；尚未建立包内原始请求 URL 的地区关系。`AppleLocale=zh_CN` 只表示应用区域/语言，不是 Apple Music 商店地区。无登录模式可以显示当前项的现成 TTML，但不能为不明地区磁盘资源补一个猜测的 storefront 再持久化或静默替换。

## 封面：原生 URI 的资料库 ID 获得了文件头对应证据

在原先歌曲 `1507812024` 的成功样本后，本轮继续只读观察自然变化的当前项。保存的[新封面实测](native-artwork-followup.json)是歌曲 `1708309190`、队列 `23638`：

```text
native NowPlayingItem
  → existing Artwork/RawUri
  → amp-artwork-id://2472523948121972822.dbid/766C1591-A883-4F09-AC34-5A43FABFDB5C_1.1
  → verified library header ID
  → artwork.sqlite.cache_items.artwork_id
  → artwork/766C1591-A883-4F09-AC34-5A43FABFDB5C_sk1.jpeg
```

图片 **600×600、status=1、文件存在且 SHA-256 与索引相同**。Radio/Store 没有这个 UUID；原生身份、Artwork/URI/HSTRING 指针的前后复查均稳定。另一个中途样本 `1841791894` 也观察到另一张 600×600 本地图，但未把临时输出当作保存的新报告。

本轮 [native_artwork_audit.py](../../examples/native_artwork_audit.py) 增加有界读取相邻私有资料库**前 0xa0 字节**，不把它当 SQLite，不解析/解压正文：

| 观测点                                                     | 结果                                                          |
| ---------------------------------------------------------- | ------------------------------------------------------------- |
| 原生封面 URI authority                                     | `2472523948121972822.dbid`                                    |
| `Library.musicdb`                                          | `hfma`，头长度 `0xa0`，`+0x30` 的 little-endian u64 为同一 ID |
| `Library Preferences.musicdb`                              | 同一头形状和 `+0x30` ID                                       |
| 两个头中的版本文本                                         | `1.7.0.155`                                                   |
| `com.apple.amp.mediasharingd.plist` 的 `shared-library-id` | 同一 ID；只读取和报告这个非凭证字段                           |

两次头读取的文件状态前后未变；报告记录头 SHA-256，未保存完整媒体库正文。Radio/Store 目录没有这两个相邻私有库文件，因此它们没有通过这条头关联。

这是 `.dbid` 到已观察媒体库目录的直接对应证据，比“几个库里第一个 UUID 命中”更严格。**仍是一个资料库与当前文件格式的证据**：尚未验证多资料库、迁移/自定义路径、同 ID 冲突、Radio/Store 的关联方式或文件格式升级。客户端偏好只能交叉印证，不能代替实际目录文件头。正式实现必须识别已验证格式、取得唯一匹配目录并保守拒绝冲突，不能硬编码本机 Music 路径。

探针保持 Apple DLL/系统 `iertutil.dll` 哈希门控，仅查询/读取目标进程；不调用 getter 来物化缺失 URI。保存样本发现阶段读取约 741 MiB，仍是研究工具；正式实现应复用 Rust worker 已有发现结果，绝不能每次封面请求重新扫描。

## 离开“额外登录”的具体缺口

- **歌词基础显示已可直接启动**：优先当前项 TTML；有 Word 就显示真实逐字，只有 Line 就显示逐行。
- **封面还需要生产接入**：目前 `overlay/artwork.rs::load` 先要求二字母 storefront，再查 amlyric 自己的缓存/目录接口。没有 amlyric session 时 storefront 为空，现有路径在这里返回；原生 Artwork→资料库头→文件的已验证路径可解除对这个 storefront 的依赖，但尚未接入。
- **缓存用于补充，不能承诺逐字全覆盖**：完整响应身份和地区仍需验证。当前内存与磁盘同为 Line 时，换一种本地读取方法不会增加不存在的时间信息。
- **失败继续保持清晰语义**：客户端没有资源、URI 尚未物化、缓存已变/丢失、路径/格式未知时记作未命中，不猜身份、地区或图片，不要求导出客户端凭证。

本轮验证了 Python 编译/格式、正式状态子进程、客户端缓存精确身份、原生 Artwork 与资料库头/图片关系。没有改生产 Rust，也没有重跑与本轮无关的全部 GPU/音频检查；不据此声称可听同步、断网覆盖率或所有播放路径已完成。
