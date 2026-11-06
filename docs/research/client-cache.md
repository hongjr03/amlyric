# Apple Music client cache research

> 后续正式实现已移除额外登录/接口获取，沿已验证的原生 Artwork 关联读取本地封面，见[客户端资源验证](../validation/client-resources.md)。磁盘歌词响应仍是研究证据；正式歌词只使用当前项 TTML。下文保留当时研究范围。

本次是只读调研，未接入正式资源选择，也未修改正在运行的界面。方块等待态方案已撤销。

后续进展见[无需额外登录的资源研究](no-login-resources.md)：正式程序在全新 amlyric 数据目录下仍可显示原生歌词，新增另一首歌的 Artwork→本地图片样本，并观察到 `.dbid` 与两个相邻资料库文件头 `+0x30` 及共享资料库偏好一致。下文保留首轮证据的范围与当时限制。

复查工具：[client_cache_audit.py](../../examples/client_cache_audit.py)，结果：[client-cache-audit.json](client-cache-audit.json)。只输出资源 ID、结构计数和哈希，不输出歌词正文、认证头、Cookie 或音频；未发送网络请求和播放控制。SQLite 使用 `mode=ro`、`query_only`，不执行写入语句。在线 WAL 数据库仍可能由客户端自行变化；报告的计数不应视为跨数据库原子快照。Python 仅为可选研究工具。

## 歌词：已找到精确 ID 的磁盘响应

实际位置：

```text
%LOCALAPPDATA%/Packages/AppleInc.AppleMusicWin_nzyj5cx40ttqa/
  AC/INetCache/<bucket>/syllable-lyrics[n].json
```

本次报告共检查 15 份歌词 JSON。这是随播放自然变化的网络缓存，不是完整曲库，也不能按文件名里的编号或修改时间确定当前歌曲。

响应包含 `data[].id`、`type=syllable-lyrics`、`attributes.playParams.catalogId`、`playParams.id` 和 `ttmlLocalizations`。`playParams.id` 可为 `AP_<catalogId>`，不能把这个值原样当成原生 AdamId。

本次原生当前项为歌曲 `6793039293`、队列 `23358`；审计前后身份一致。对应文件 `874MDM9J/syllable-lyrics[3].json` 的 `data[].id` 和 `playParams.catalogId` 均匹配；其中完整 TTML 与原生内存复制的 TTML 的 UTF-8 SHA-256 **完全一致**，36 个段落、274 个带起止时间的 span。审计更早曾在当前项 `824667949` 对应文件中也看到精确 resource ID，但该早期检查未保存完整审计结果。

这已证明至少有可复用的客户端磁盘歌词，不需要再次联网才能取得同一份内容。尚未证明其离线命中率、缓存淘汰后的行为、其它安装路径或不同地区资源的一致性。

响应本身没有显式 storefront，尚未拿到对应原始请求 URL 的地区信息。普通进程的 `FindFirstUrlCacheEntryW` 本次返回无条目（259），而包内文件仍存在；不能据此说缓存为空，也不能把当前登录地区强行赋给这些文件。包隔离的缓存索引访问需继续研究。

建议的接入门槛：

1. 原生 AdamId 和队列仍是唯一当前身份来源；本地缓存不承担识曲。
2. 只接受目标资源 ID 与 `catalogId` 一致的已知响应格式；逐份解析、按完整资产选取，不拼接时间轴。
3. 优先复制当前项现有 TTML。磁盘路径提供已有资源的补充；保持 Word 不被 Line 覆盖。
4. 建立原始请求 URL/地区关联后再用于 storefront 下的持久化。未建立地区关联的资源不能冒充已验证的地区资产，尤其不能静默覆盖已显示的等精度资源。
5. 读取有大小、数量和扫描频率限制；不逐帧扫描磁盘。复查读前后文件状态，丢弃并重试变化中的文件。不能假定这种复查足以防止所有并发替换。
6. 未命中继续走现有本地缓存和必要的网络补充；客户端缓存不会覆盖所有歌曲。

## 封面：已验证一个当前项到本地文件的完整样本

三处实际索引：

```text
<package>/LocalCache/Local/Apple/AMPLibraryAgent/Radio_2/artwork.sqlite
<package>/LocalCache/Local/Apple/AMPLibraryAgent/Store_1/artwork.sqlite
%USERPROFILE%/Music/Apple Music/Apple Music Library.musiclibrary/artwork.sqlite
```

三者具有 `artwork_source`、`cache_items`、`item_to_artwork`；本次分别有 11、52、2166 条图片索引，以及 60、482、4388 条 item 映射。主媒体库路径只是本机观测，不能当作所有用户的固定位置。

观测到文件约定 `artwork/<artwork_id>_sk<size_kind>.<extension>`。有界检查了 Radio 的 11 张、Store 的 52 张及媒体库前 64 张，共 **127 张**；全部存在、图片头有效，文件 SHA-256 与索引 `image_hash` 一致。可直接读取客户端已经下载的图，不需要复制其认证信息。

但是 `item_to_artwork.item_id` 是内部标识，`remote_id` 也不是通用 AdamId。对本次当前歌曲查两个字段均 **0 条直接命中**；更早的当前歌曲查询同样没有命中。不能用 `item_id == AdamId`、队列 ID、封面文件时间、歌名或专辑相似性替代这段关联。

`LocalCache/Local/Apple Computer/Cache.db` 有 CFURL 缓存表，但本次 `cfurl_cache_response` 为 0，不能从它建立资源关系。`Library.musicdb` 不是 SQLite（文件头 `hfma`），不能把它当 SQLite 强开，也不应为了封面贸然解析整个私有媒体库。

更有针对性的入口是 **当前原生项的 Artwork 对象**。静态 metadata 和对应版本反汇编表明：

| 当前版本的入口                         | 观测                                                        |
| -------------------------------------- | ----------------------------------------------------------- |
| `INowPlayingItem.get_Artwork`，slot 11 | 函数 RVA `0x2eaedc`，复制 interface `+0xd0` 的对象指针      |
| 实际 Artwork interface vtable          | RVA `0xb11450`                                              |
| `IArtwork.get_Uri`，slot 16            | 函数 RVA `0x20d0bc`，复制 interface `+0x38` 的 URI 对象指针 |
| `IArtwork.get_Format`，slot 10         | 已存在字符串位于 interface `+0x20`                          |

[反汇编与实测元数据](native-artwork-layout.json)基于 Apple Music `1.1792.39682.0 x64` 和已核实的 `AMP.Services.dll` SHA-256；外部探针仅申请 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`。扫描约 509 MiB、找到唯一工厂，读取当前项确有 Artwork，读前后 item/Artwork 指针未变。未调用 getter、未 QueryInterface、未注入、未写目标内存。指针稳定复查不是完整 ABA 防护，也没有证明 URI 对象的具体字符串布局。

最初验证到 URI 对象时尚未完成字符串读取或封面命中；下节记录了随后完成的 RawUri 与图片 UUID 命中。不同 CDN 尺寸 URL 必须有明确资源键关系，不能随意删改路径后声称相同；仅允许验证过的 Apple 域名和本地缓存根目录，不访问任意 URI。

## 封面原生入口的后续验证

在上述索引审计之后，继续沿当前原生项读取，已建立一个完整封面命中：原生歌曲 **`1507812024`**、队列 **`23375`** → `NowPlayingItem +0xd0` 的 Artwork → `Artwork +0x38` 的 URI → 已存在的 RawUri HSTRING → 客户端媒体库图片。

已有 URI 的结构为：

```text
amp-artwork-id://<database-id>.dbid/<artwork-uuid>_1.1
```

本次 `<artwork-uuid>` 为 `874F2145-5D3F-47ED-81AC-797D092DC321`，直接命中主媒体库 `cache_items.artwork_id`，对应 `artwork/<uuid>_sk1.jpeg`，**600×600、status=1、文件头有效，文件 SHA-256 与索引完全一致**。Radio/Store 两个库没有这个 UUID。把 URI 当普通 CDN 地址去精确匹配 `artwork_source.location` 没有命中；URI 的 `.dbid` 数字也没有命中 `item_to_artwork.item_id`。有效的关联是当前原生 URI 里的图片 UUID，不是歌曲 ID、数据库 ID 或修改时间。

系统 URI getter 位于本机 `iertutil.dll`：RawUri slot 16/RVA `0x41760` 的反汇编表明缓存 HSTRING 位于 `+0x78`，AbsoluteUri slot 6 的缓存位于 `+0x80`。本次 RawUri 已存在，AbsoluteUri 尚未物化；探针只复制已有 RawUri，未调用 getter 去创建字符串。系统 DLL SHA-256 也被门控为 `bb005953b1d8a44c36394662bd16425dacced13e9716b1f3e14b4108e285542a`。这增加了一个系统版本依赖，不能只验证 Apple DLL 就泛用这些偏移。

可复查工具为 [native_artwork_audit.py](../../examples/native_artwork_audit.py)，可选依赖见 [cache-research-requirements.txt](../../examples/cache-research-requirements.txt)。它有 2 GiB/12 秒发现上限和唯一根校验，实际扫描约 509 MiB；读前后复查工厂/player/item/descriptor、AdamId 字符串、队列、Artwork/URI 指针，结果稳定。这仍不是原子快照或完整 ABA 防护。工具仅用于研究，不是每次获取封面都执行扫描的正式设计。

因此，封面缓存方向已有实际依据，下一步是把它收敛为有类型验证、生命周期管理、可配置媒体库路径和失败回退的 Rust 只读通道。需继续覆盖自然切歌、库内/库外歌曲、Radio/Store 库、未物化 URI、UUID 多库冲突、淘汰与升级。`.dbid` 到媒体库的权威对应关系及跨库 UUID 冲突仍未验证；正式选择不能仅按第一个命中的库。

这次没有接入正式链路，也没有增加网络请求或播放控制。已有一首歌的成功样本不等于所有播放路径均已验证。

## 与主唱身份问题的交叉发现

当前歌曲 `6793039293` 只有 `v1` 一个 agent，却有 **2 对同 agent 段落时间重叠**。本次磁盘样本中 7 个资源存在同 agent 重叠。另一个资源 `1440742911` 有 6 个 agent（包含 `type=group`），2 对同 agent 重叠和 14 对不同 agent 重叠。重叠统计为带显式起止时间的段落对；不等同于持续时刻数或解析后的全部嵌套声部。

这直接支持用户的区分需求：多句同时出现不等于多个歌手；`group` 也不等于伴唱。正式 UI 当前把 `agent_lane` 的奇偶映射成 `alternate: bool`，仅把完成高亮从暖白变为冷白，同一背景下难以辨认，第三个 agent 又会重复第一组。

新的[主唱身份对照页](../design/voices/index.html)用于讨论稳定 agent 色调、同 agent 连续句的关联。后续按用户意见移除小形状，改为封面代表色与协调色板，并保留单声部封面网格及颜色过渡。它未改动正式界面，未更改真实歌曲或 TTML，也不推断歌手姓名。单 agent 多句、两 agent 交错、六 agent、多人同句和未知 agent 都是独立合成案例。
