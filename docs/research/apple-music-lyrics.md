# Apple Music Windows 歌词链路调研

本文保留实验时的结论与命令。所述一次性研究工具及旧注入代码已从工作树删除，可用 `git show 3b44786:<路径>` 查看；当前运行方式见[README](../../README.md)。

初轮调研时间：2026-10-29（UTC），后续实验跨至 2026-11-03。环境：当前 Windows 机器、本地已登录会话、Apple Music 中国区。本文对应实验阶段尚未修改正式播放链路；随后已接入原生客户端模型与逐字歌词，当前实现见[README](../../README.md)。初轮只观察，后续独立实验使用过公共暂停/恢复和 seek 往返。最新版本与证据见[新版本原生时钟与外部 COM 实验](./native-playback-followup.md)。

## 结论

现有方案有可用的基础，但“SMTC 元数据 → 唯一 songId → 普通 lyrics → 本地插值”不能作为可靠逐字歌词的完整设计。需要分别解决曲目身份、歌词资产、播放时间和数据质量，不能用“搜索结果必须唯一”代替识别，也不能用整行扫亮代替逐字时间。

本次确认了五件事：

1. **当前机器能取得真实逐音节歌词。** 同一会话、同一 songId 下，歌曲详情的 `lyrics` 返回行级 TTML，独立的 `/syllable-lyrics` 可以返回 Word TTML。无需先引入其他歌词平台。
2. **匹配不唯一有可自动解决的真实案例。** 当前《Fortnight》的两个同专辑 songId 返回逐字节相同的 TTML。现有程序仍将其拒绝。
3. **ISRC 不能直接充当歌词时间轴的唯一键。** 该曲 8 个同 ISRC、同时长候选返回两套逐字资产；两套正文相同，但最大行起止时间差为 439ms。
4. **换接口还不够。** 当前解析器丢失词间空格，渲染器没有使用音节结束时间，时钟遗漏 SMTC 的原始更新时间，已有行级缓存会阻止新数据下载。

5. **原生曲目身份与实际媒体时间都有直接入口。** 进程内 `NowPlayingItem.ContentDescriptor.AdamId` 已实测返回当前 songId；播放中进一步观察到 `AVCFPlayerItemGetCurrentTime` 返回 CMTime。但从探针线程主动调用失败，随后位置更新异常。时钟桥接的线程要求与输出对齐仍未验收，见[播放期间重试报告](./native-playback-clock.md)。

建议以已验证的 Apple 原生 `AdamId` 作为身份主通道，独立获取 `/syllable-lyrics`。原生位置的时间基准和播放、seek、暂停/恢复行为需要继续验证；SMTC 可作通知或回退来源，不再预设它是 truth source。进程内桥接属于非公开、版本相关的 hack，实测范围和未完成项见第 6 节。

## 1. 方法与证据边界

检查了 `src/catalog.rs`、`smtc.rs`、`ttml.rs`、`clock.rs`、`resolver.rs`、`engine.rs` 和 `ui.rs`。使用新增的 `examples/research_probe.rs` 读取现有 DPAPI 会话，对 Apple 域名发起 GET 请求，仅输出曲目元数据、HTTP 状态和 TTML 结构计数，不输出凭据或歌词正文，不更新应用歌词缓存。

在线实验包括：

- 对当前 SMTC 曲目搜索，核对 8 个通过现有标题、歌手、时长筛选的候选。
- 请求上述 8 个候选的普通歌词和逐音节歌词，直接比较返回的 TTML 字符串。
- 对已有 14 个缓存 songId 分别请求两种接口。
- 对两个《Fortnight》版本测试本地化参数和两种 user-token header 名称。
- 读取当前暂停会话的 8 次 SMTC 时间线快照。

后续增加精确版本匹配的临时 Frida 进程内探测，读取 Apple 原生 WinRT getter，记录 AdamId、播放队列项、位置、状态及歌词结构。还检查了本地数据库、包清单、WinMD 和候选音频时间 API；详见第 6 节。初轮未发送播放控制；后续公共控制实验单独记录。未读取凭据或音频，结束时卸载 hook 并 detach。

样本取自本机已有缓存和当前曲目，**不是随机抽样，不能推算全曲库覆盖率**。未做扬声器/音频回环测量，未验证其他地区或账号。后续暂停/恢复捕获到媒体时钟保持与前进，但 seek 实验尚无引擎重锚定证据。本地缓存中的某个 ID 现在返回 404，只能说明该 ID 在这次国区请求中不可用。

可复核的结构化摘要见 [2026-10-29-results.json](./2026-10-29-results.json)。报告中的诊断性文本比较只用于检查当前样本；不应直接作为生产级 TTML 规范化算法。

## 2. 曲目识别：songId 不唯一不等于歌词不可用

### SMTC 的公开信息有边界

微软公布的 `GlobalSystemMediaTransportControlsSessionMediaProperties` 包含 Title、Artist、AlbumTitle、AlbumArtist、TrackNumber、Subtitle、Thumbnail 等属性，**没有 catalog songId、ISRC 或歌曲 URL 属性**。[S1]

`SourceAppUserModelId` 标识应用，不标识歌曲。增加 SMTC 轮询频率不会产生这些缺失的身份信息。UI Automation 可能补充界面上的字段，但其公开能力是访问 UI，不能据此保证 Apple Music 暴露稳定 songId。[S8]

因此，继续跟随官方 Windows 客户端时，元数据搜索仍需要不确定性的处理机制。尚未发现可直接替代搜索的公开 Windows 接口；这不等于证明所有非公开方式都不可行。

### 当前可复现的失败

SMTC：

```text
Fortnight (feat. Post Malone)
Taylor Swift
THE TORTURED POETS DEPARTMENT
duration = 228000ms
```

目录搜索保留 8 个同名、同歌手候选，目录时长全部为 `228966ms`，ISRC 全部为 `USUG12401028`。

| songId | 专辑 | 逐字 TTML 组 | 时间单元数 |
| --- | --- | --- | ---: |
| 1736268194 | THE TORTURED POETS DEPARTMENT | A | 375 |
| 1736268216 | THE TORTURED POETS DEPARTMENT | A | 375 |
| 1742074018 | THE TORTURED POETS DEPARTMENT: THE ANTHOLOGY | A | 375 |
| 1742057775 | THE TORTURED POETS DEPARTMENT: THE ANTHOLOGY | B | 427 |
| 1747337111 | Fortnight (feat. Post Malone) [BLOND:ISH Remix] - Single | A | 375 |
| 1755063016 | Fortnight (feat. Post Malone) [Acoustic Version] - Single | B | 427 |
| 1771718400 | THE TORTURED POETS DEPARTMENT  TS The Eras Tour Setlist | B | 427 |
| 1771722007 | THE TORTURED POETS DEPARTMENT  TS The Eras Tour Setlist | B | 427 |

这里列的是**专辑名称**，不是把歌曲标题中的 Remix/Acoustic 当成原版；这些候选歌曲标题本身都与 SMTC 相同。

A 组内的 4 份原始 TTML 完全相同；B 组内的 4 份也完全相同。两组之间正文按段落收集、合并空白后相同，但时间轴不同：A 为 22,515 字节、375 个 timed span；B 为 24,777 字节、427 个 timed span，最大行边界差为 439ms。

现有 `pick()` 的规则要求最终只有一个 songId。专辑完全相等后剩下两个 A 组条目，仍然失败。**在这个具体案例中，两者歌词资产完全等价，本可以显示。**

但也不能把 8 个同 ISRC 条目直接全部合并。真实实验已经证明同 ISRC 不保证同一份歌词时间轴。Apple 的文档将 ISRC 定义为录音代码，并未承诺它唯一标识歌词资产。[S4]

### 原生 ID 不可用时的回退识别决策

将“播放器中的歌曲”“目录发行条目”“歌词资产”分开考虑：

1. 保留标题、歌手、专辑、时长、版本标识和候选证据，先排除明显不同的 Live/Remix/重录/剪辑版本。
2. 专辑可用时，先尝试专辑约束；不要让无关发行条目把同专辑的安全结果重新变成歧义。
3. 对少量剩余候选分组检查。ISRC 和时长用于组织候选、减少请求；实际歌词内容与完整时间轴用于确认是否等价。限定候选数和请求并发，不能对整个搜索结果无限拉取。
4. 如果候选对应同一份歌词资产，可以直接显示，并保留多个来源 songId 的证据。第一阶段可只接受原始 TTML 完全相同；更宽松的规范化必须覆盖正文、时间、空格、背景人声、翻译和 offset，不能只比较文本。
5. 如果仍有不同时间轴，允许用户选择一次并保存绑定。不要随机选，也不要要求用户每次切回都重新选择。
6. 当前曲目识别与缓存键至少纳入专辑、storefront 和版本信息；时长抖动应通过独立判定处理，而不是把整秒截断的字符串同时用作所有身份。

现有搜索只取前 25 个结果；标题归一化只处理空白和大小写，歌手使用包含判断。它们都只是候选规则，不能证明搜索完整或录音一致。需要真实失败样本驱动改进，避免用删掉所有括号等宽泛规则提高表面命中率。

## 3. 歌词接口：普通 lyrics 和 syllable-lyrics 的结果确实不同

当前路径：

```http
GET https://amp-api.music.apple.com/v1/catalog/cn/songs/{id}?include=lyrics&extend=lyricsExcerpt
```

当前提取字段：

```text
data[0].relationships.lyrics.data[0].attributes.ttml
```

本次验证的逐音节路径：

```http
GET https://amp-api.music.apple.com/v1/catalog/cn/songs/{id}/syllable-lyrics
```

提取字段：

```text
data[0].attributes.ttml
```

两个路径使用同一个公开 Web developer token 和已有用户会话。`1736268194` 的实际差异：

| 路径 | HTTP | TTML timing | 行数 | timed span 数 |
| --- | ---: | --- | ---: | ---: |
| 普通 lyrics relationship | 200 | Line | 44 | 0 |
| syllable-lyrics | 200 | Word | 44 | 375 |

MusanovaKit 源码直接使用 `/syllable-lyrics`；LyricaAME-py 也使用这个接口，并支持歌词语言、脚本和本地化扩展。[S5][S6] 本次是独立实测后确认可用，结论不依赖第三方 README 的功能宣传。

### 已有缓存样本的在线复查

原有 14 份缓存共 479 行，逐字时间单元全为 0。在线重新请求后的结果：

| songId | 普通 lyrics | syllable-lyrics | timed span 数 |
| --- | --- | --- | ---: |
| 1470175677 | Line | Line | 0 |
| 1478107677 | Line | Line | 0 |
| 1523636637 | Line | Line | 0 |
| 1568844310 | Line | Line | 0 |
| 1585649090 | Line | Line | 0 |
| 1601637700 | Line | Line | 0 |
| 1671492883 | 404 | 404 | — |
| 1682846350 | Line | Word | 76 |
| 1739659144 | Line | Word | 315 |
| 1747448093 | Line | Word | 145 |
| 1800580293 | Line | Word | 317 |
| 1847588161 | 404 | 404 | — |
| 547978566 | Line | Line | 0 |
| 6793039293 | Line | Word | 274 |

因此，之前观察到缓存没有逐字时间，**不能直接归因于 Apple 没提供**：至少这 5 首是当前获取路径漏掉了数据。同时另有 7 首在这次请求中确实只返回行级时间，接口名字不能当作数据质量保证。

### 参数、header 和响应形状

额外测试：

```text
/syllable-lyrics?l%5Blyrics%5D=en-GB&l%5Bscript%5D=en-Latn&extend=ttmlLocalizations
```

在两个《Fortnight》ID 上，HTTP 都为 200，但 TTML 转移到了 `attributes.ttmlLocalizations`；本次该字段直接是 XML 字符串，`attributes.ttml` 不存在。解析器必须识别已经验证过的响应形状，不能把固定字段缺失直接视作无歌词。

`media-user-token` 与 `Music-User-Token` 两种 header 在上述带本地化参数的请求中都成功；这不能证明所有接口都接受两者，也没有验证无用户 token 的权限。暂不建议因第三方封装的命名差异而更改整个认证逻辑。

这些是 Apple 前端/非公开接口，公开 MusicKit 的 `hasLyrics` 等元数据不等于歌词正文的稳定公开授权接口。[S4] 需要把此依赖与错误类别隔离，保留最后成功结果。不能从当前一次 200 推出长期可用性保证。

## 4. 解析、渲染与缓存：逐字数据拿到后仍会被处理错

### 当前解析的确定问题

当前解析器将普通文本收进 `l.text`，timed span 的文本收进 `syllables`；只有 `l.text.trim()` 为空时才拼接音节。这带来两类问题：

- `<span>hello</span> <span>world</span>`：中间空格只在 `l.text` 中，拼接音节时丢掉，得到 `helloworld`。
- 普通文字和 timed span 混合：普通文字不为空时，整行只保留普通文字，漏掉音节中的正文。

《Fortnight》A 组的 44 行逐音节 TTML，在原样收集段落正文与当前解析结果的诊断比较中全部不一致；相同歌曲的普通行级 TTML 没有这个差异。源代码和简单 XML 示例进一步确认空格丢失机制。

当前只有一套 `syl_begin/syl_end` 临时变量，无法正确表达嵌套 span 的上下文；XML 解析错误会结束循环后继续返回已有行；还未处理复杂的背景人声、命名空间变体、完整时间表达式、歌词原生 offset 等。AMLL 的解析器显式处理语言、timing、背景人声、翻译/音译与单词边界，可作为格式覆盖参考，不能只照搬一个最简单 span 示例。[S7]

逐字的正确单位也不一定是一个汉字。Apple 返回的是定时 span/音节，可能包含多个字符；span 内按字形宽度插值是显示策略，不应宣称数据源提供了每个字符的独立时间。

### 当前高亮的确定问题

`ui.rs` 只检查 `t >= syl.begin_ms`，一到音节开始就把整个音节加入已唱文本。保存的 `end_ms` 没有参与高亮计算。没有音节时，则用整行起止时间和整行宽度做匀速扫亮。

需要依据音节的 `[begin, end]` 计算局部进度，并用**同一份整行排版结果中的字形位置**定位高亮边界；不要不断重排字符串前缀，避免字体连字、字距和复杂文字 shaping 改变测量结果。背景人声和重叠行需要相应的数据模型。

只有行级时间时，应显示正常行级歌词；若提供估算动画，要明确它是估算。真实逐字能力应由有效的 timed span 决定，而不是由接口名称、`hasTimeSyncedLyrics` 或是否存在文本决定。

### 已有缓存会挡住修复

`engine::start_for_track` 在本地歌词命中后直接进入 Ready，之后不再请求接口。因此仅换成 `/syllable-lyrics`，原有 14 首仍可能永远显示旧行级结果。

缓存至少需要记录 schema/parser 版本、来源接口、storefront、时间精度、获取时间与歌词资产信息。旧行级数据可以立即显示，再后台检查是否有更高精度；不能清空整个缓存逼用户重来，也不能把“升级逐字失败”变成“已有歌词消失”。404 的绑定应能重新解析；失败、无逐字和登录失效也需要不同的重试策略。

## 5. SMTC 回退时钟：其时间语义不等于读取时间

微软明确规定：[S2][S3]

- `LastUpdatedTime` 是时间线最后更新的 UTC 时间。
- `Position` 是在 `LastUpdatedTime` 对应的播放位置。

当前 `smtc.rs` 取到 `Position` 后将 `Instant::now()` 记为 `sampled_at`，丢掉了原始更新时间。`clock.rs` 后续只能补偿“读取后过去了多久”，不能补偿“读到的数据原本已旧了多久”。因此即使歌词时间完全正确，也仍可能滞后或抖动。

正确的基本处理是，在确认播放状态、时间戳有效且没有发生状态切换时，以 `Position + (接收时 UTC - LastUpdatedTime)` 估计接收时位置，再锚定本地单调时钟。暂停不外推；未来时间、过旧时间、seek、切歌、系统时钟变化和不一致快照都需要检查。进度、状态和元数据来自不同读取，不能视为原子快照。播放器事件可以用于触发更新，并保留有限轮询纠错。

当前暂停会话实测 8 次快照位置始终为 50000ms，更新时间距读取已经约 7800 万毫秒。**这不是播放延迟测量，也不能用这个年龄直接外推暂停位置**；它说明不能把旧时间戳忽略，也不能无条件相加。

需要修正“时间永不倒退”这一过宽约束：正常插值应平滑，但用户往回 seek、重新播放、负偏移以及确实需要的重锚定必须允许回退。当前 `err.abs() > 1500` 分支本身也允许倒退，代码与注释并不完全一致。

目前未测出跟随官方 Windows 客户端时的可听误差上限。要声称 50ms/100ms 等精度，需要播放中采样、暂停/恢复/seek 回归以及音频回环或等价参考；提高渲染 FPS 不能代替验证。

## 6. Apple 原生客户端：身份可以直接读取，播放时间仍需标定

### 已验证的进程内身份通道

初轮安装版本是 Apple Music `1.1540.23042.0 x64`，以下 ABI 与样本描述该版本。随后升级为 `1.1792.39682.0 x64`，部分 IID 和 slot 已变化；重新核对后的 profile 与实验见[后续报告](./native-playback-followup.md)。`AMP.Services.winmd` 定义了以下非公开 WinRT 接口：

- `AMP.Services.Player` 的静态 `Current` 属性返回客户端已经建立的播放器对象。
- `IPlayer.NowPlayingItem` 返回原生播放项。
- `INowPlayingItem` 有 `CurrentPosition`、`Duration`、`PlayQueueItemID` 和 `LyricsInfo`；字段的单位精度不等于音频同步精度。
- 通过 `IContentDescriptorDriven.ContentDescriptor`，可读取 `IContentDescriptor.AdamId` 和云目录标识状态。
- `PlayerState` 报告播放/暂停状态；歌词对象能返回本地 TTML。

这不是只根据 DLL 符号猜测。在匹配安装版本上，以临时 Frida session 附加**正在运行的 Apple Music.exe**、调用上述只读 getter 后，实测返回：

```text
title             Fortnight (feat. Post Malone)
adamId            1736268194
playQueueItemId   24411
position           50.639 s
SMTC position      50.000 s
native duration   228.964 s
SMTC duration    228.000 s
lyrics             本地 TTML，Line 精度
```

在稍后的独立采样中，当前播放项已成为《无名氏》，`AdamId` 为 `1833625221`，`PlayQueueItemID` 为 `24415`。之后另一次暂停采样读到《下个星期去英国》，`AdamId` 为 `1598246579`，位置在约 2.3 秒的观察内保持 `3.539s`。这些是不同时间的快照，说明该通道可读取不同当前项；**没有连续记录切歌边界，不能据此声称切歌一致性已验证**。探针没有发送播放控制命令。

附加需要对正在运行的 `AppleMusic.exe` 做进程内探测；外部直接激活 `AMP.Services.Player` 返回类未注册。`AMPLibraryAgent.Proxies.dll` 的 COM/WinRT 接口包括 `IAMPLibrary` / `IAMPMusicLibrary`；其中 `IAMPLibrary` 还定义 `PlaybackEventHandler`、`PlaybackEventWithCallbackHandler` 和 `MediaAppExecAgentCommandAsync`，所以不能仅凭接口名把它排除为播放 IPC 候选。初轮 COM library 激活失败；后续通过复制 proxy DLL 并仅在观察器进程注册代理，已成功激活、QI、Setup 自己的连接、订阅与清理。但短窗口收到零事件，尚未取得当前播放数据，也不能称为已验证的跨进程 Player 接口。

### 身份与歌词来源应拆开

原生 `AdamId` 可以直接作为当前播放项身份，不再对 `Fortnight` 的 8 个候选进行标题搜索。然而原生 `LyricsInfo.GetTTML` 本次返回 UTF-16 长度 6,037 的行级 TTML；目录 `/syllable-lyrics` 已实测能返回 375 个 Word 时间单元。准确的组合应当是：

```text
Apple Music 内部 NowPlayingItem.AdamId
    + PlayerState / NowPlayingItem.CurrentPosition / Duration
    + Apple /syllable-lyrics(AdamId) 的逐音节时间轴
```

原生 `LyricsInfo.GetTTML` 初轮返回 UTF-16 长度 6,037 的行级 TTML，而新版本《stay》返回 207 个 timed span 的 Word TTML。应按实际解析质量选择原生或服务器资产，保留 `/syllable-lyrics` 补充获取路径，不能假定某一来源恒为行级或恒为逐字。新主链路不需要针对正在播放的歌曲调用 catalog search；目录搜索只可作为原生 ID 暂缺时明确标记的 fallback。

### 进程内 `CurrentPosition` 不是原子、持续刷新的音频时钟

对版本匹配的 `AMP.Services.dll` 只读反汇编发现，`NowPlayingItem.CurrentPosition` getter 是客户端对象的字段访问，不是对输出音频设备时间的实时查询。暂停时短时采样位置不变。播放中实测它在约 250ms 间隔的相邻样本中重复，随后跳增 280/530/540ms 等。**这些是位置增量，可能受客户端更新调度和采样相位影响；不等于字段更新周期，也不是相对音频的误差测量。**

初轮短窗口没有命中 AVFoundation/CoreMedia getter。用户开始播放后重试，先捕获到 `CoreAudioToolbox → WASAPI` 的实际输出调用，随后在另一播放窗口捕获到 32 次 `AVCFPlayerItemGetCurrentTime`。运行时播放器实现存在不同分支，不能把最初零命中泛化为不使用 AVFoundation。WASAPI 设备时钟会跨曲累加，不能直接当歌曲时间；私有 AVFoundation getter 的主动 RPC 调用则失败并伴随后续进度停更。完整证据与异常边界见[播放期间重试报告](./native-playback-clock.md)。

Windows `IMediaPlaybackSession` 有位置、速率、播放状态及位置变化事件，`IMediaPlayer3.PlaybackSession` 可取得对应会话；但在 `AppleMusic.exe` 本地 COM 对象和 `AMPLibraryAgent` 的非公开音频图之间，当前还没能证明这是承载 Apple 实际输出的同一个 session。不能把自己进程新建的 MediaPlayer 或音频设备位置当作 Apple 位置。

因此当前证据等级是：

- **高置信曲目身份：已解决。** 对该客户端版本，原生 NowPlayingItem 暴露 `AdamId`。
- **准确进度：部分解决。** 原生对象提供明显比 SMTC 精细的媒体时间，但其更新和时间基准仍需在实时播放、seek、暂停/恢复中校准。
- **词级歌词：已有可靠数据入口。** 原生 ID + `/syllable-lyrics` 可直接获取，不需要搜索反推版本。
- **原生媒体时间已被动读到，音频同步精度未证实。** `AVCFPlayerItemGetCurrentTime` 已有 CMTime 样本；调用线程、媒体项身份关联和 seek/切歌锚点仍需验证。从探针线程主动调用失败后已移除该实验路径；当前不能宣称形成了可靠时钟桥接。

### 工程风险与建议

这条路线比猜 ID 明确得多，但进程内读取属于 **版本相关的进程附加 hack**，应如实定位：

1. Frida 的短时探针已经验证路线可行，不等于可以把通用 Frida/server 接进最终产品。常规发版应调查更小的原生 DLL/WinRT ABI shim；可选 Frida/诊断构建用于版本逆向和回归。
2. 每次只允许对已核对版本和架构使用已确认的 IID、vtable 方法顺序。版本或接口布局不符时应停止读取、回退到可见状态，绝不能按旧偏移继续解引用。
3. 只读取当前媒体 ID、位置、状态、时长与可选歌词；不提取音乐账户 token、密钥或无关进程数据，不发播放命令，不读取/导出正在播放的音频。
4. 曲目标识以原生 `AdamId` 和 queue item 为核心。已确认 Player、NowPlayingItem、PlayerState 均支持 WinUI `INotifyPropertyChanged` 接口；暂停窗口中可注册/移除处理器，但未观察到事件。播放、seek、切歌时的实际事件名、顺序、线程及失效对象仍未验证，不能声称订阅方案已经稳定。
5. 在线逐词接口仍为非公开 Apple 接口，返回结果要缓存、限速、保留旧歌词并按精度降级。
6. 不把本地 `PlayQueueState.plist` 当 truth source：当前文件 mtime 是 2026-10-20，`currentTimeMS` 为 0，与 2026-10-29 活跃原生对象不对应。它是持久化队列而非实时状态。

版本锁定的 getter-only 诊断程序与接口扫描器在 `examples/native_player_probe.py`、`src/native_player.js`、`examples/inspect_native_metadata.py`（旧的 `examples/native_player_probe.js` 保留用于历史配对工具）。可复核的原生 WinRT metadata、最初的原生进程快照和 Windows 未关联的播放引擎调用计数见 `2026-10-29-native-metadata.json`、`2026-10-29-native-player.jsonl` 和 `2026-10-29-windows-engine-experiment.json`。这些探针读取 TTML 时只输出长度和 timed span 数，不输出歌词文本、不读凭据；仅保存选定元数据与结构计数，不保存原始服务器响应。`native-engine-observer.jsonl` 是候选 getter 的短时调用观察，文件名不标注暂停/播放，不能从零调用推断播放器当时的状态。

下一实验不是再比较 SMTC 与标题，而是：运行时订阅 `CurrentPosition`/`PlayerState`/`NowPlayingItem` 属性变化，对照 Windows 按钮的 pause/resume、seek 和切歌；同步标注每次原生读取与 `Instant` 接收时间。随后追踪本版本真正的 active audio-engine 对象，验证媒体时钟和实际消费音频的时间基准是否相同。只有完成这些测试，才能决定生产实现是否用原生位置直接驱动歌词，还是仅用原生 ID 做身份、另找更强的时钟证据。

## 7. 替代路线比较

| 路线 | 能解决什么 | 现实限制 | 本项目建议 |
| --- | --- | --- | --- |
| 原生 NowPlayingItem.AdamId + syllable-lyrics | 保留官方客户端；直接取得当前 songId，避开搜索消歧 | 需版本相关的进程内桥接；原生位置和真实音频时钟尚未标定 | 身份主通道候选，继续验证时钟与过渡状态 |
| SMTC + Apple 目录 + syllable-lyrics | 公开系统集成；可补充通知和兼容性 | 无权威 songId；需候选推断；时间精度未测量 | 降级与辅助来源 |
| 在自己的 MusicKit Web 播放器内播放，再向悬浮窗发送状态 | 播放器实例已有媒体 ID 和播放时间，避免从展示字段反推身份 | 改变播放入口；不是读取已运行的 Windows 原生客户端；仍需解决歌词来源 | 如果接受自有播放入口，可另作产品方向 |
| UI Automation 增强原生播放器信息 | 可能补充专辑、进度等可见字段 | 依赖版本、布局、语言与可访问性；未证实稳定 songId | 有具体缺失样本再实验，不作为保证 |
| 读取 Apple 本地网络/歌词缓存并用请求 URL/ID 关联 | 若响应元数据保留资源 ID，可重用客户端已经下载的资产 | 私有格式、淘汰、尚未下载、缓存位置变化；Windows 本机未建立稳定关联 | 可独立验证，不能恢复“最新文件就是当前歌曲”的猜测 |
| QQ/网易/社区 TTML 等额外来源 | 可补充当前 Apple 响应缺失的逐字数据 | 同样要匹配录音；前奏、剪辑、翻译和时间轴可能不同；新增服务依赖 | 作为明确标注的补充来源，不能替代主链路正确性 |
| 音频强制对齐 | 有适配音频和正确文本时可生成估算时间 | 需要实际音频、模型、算力和准确版本；无法从元数据直接生成可信时间 | 不作为本轮修复的前提 |

Apple 官方将 MusicKit Web 定义为在自己网站播放音乐的能力。[S9] 对应播放器类型声明提供 `nowPlayingItem`、媒体 `id` 和 `currentPlaybackTime`，这是自有实例中的状态，不是外部 Windows 应用的远程查询接口。[S10]

第三方经验也不能当作稳定性保证。检查的 floating-lyrics-wam 采用 Windows 本地缓存和外部来源，明确保留匹配置信度及降级；它并没有证明“官方 Windows 当前 ID 可直接获取”。[S11] LyricsBlossom 是闭源项目，本次只把其公开说明作为能力线索，不当作已验证实现。另一些“Apple Music 风格”项目实际上使用其他来源甚至直接取搜索第一个结果，不能因视觉演示好就视为准确性的证据。

初次检查没有建立本地网络缓存与当前曲目的关联；后续进程内探针则已验证原生 AdamId 可读。两者是不同通道。本地缓存不能凭最新文件或持久化队列顺序认定当前播放项。

## 8. 建议的实施顺序与验收

前置项：先完成原生身份桥接及位置时钟验证。以下歌词修复仍有独立价值；搜索消歧仅用于原生 ID 不可用的回退路径。

### 第一批：取得并忠实呈现原源逐字数据

- 添加独立逐音节请求，保留行级降级；解析 `ttml` 和实测的 `ttmlLocalizations` 形状。
- 修复空格、混合文本、嵌套 span、实体、时间与错误处理；保留 timed span 起止、所属行和必要的背景人声结构。
- 让现有行级缓存有升级路径，旧数据继续显示；缓存引入格式版本和精度信息。
- 渲染使用音节起止时间与整行字形布局。没有真实逐字时间时显示行级效果。

验收：上述 5 首能获取 Word 数据的缓存样本升级成功；《Fortnight》375 单元和另一份 427 单元数据可完整解析；英文空格、正文和音节顺序不丢失；7 首行级样本不会被误标为真实逐字；404 不永久锁死已保存绑定。

### 第二批：消除本可避免的匹配失败

- 改为保存候选及证据；先专辑约束，再对少量候选检查歌词资产等价。
- 使两个同专辑、同 TTML 的《Fortnight》候选能够显示。
- 不把同 ISRC 的两套时间轴自动合并；对剩余不同资产提供一次选择与绑定。
- 修复缓存键缺少专辑/storefront、同曲失败无重试、重新登录后必须切歌等流程。

验收：本次同专辑重复条目不再导致不可用；同 ISRC 的不同时间轴不会被“取第一个”吞掉；选定的绑定可复用且允许修正；临时失败和会话更新能在同曲恢复。

### 第三批：建立时间精度证据

- 同步记录原生 `CurrentPosition`、播放状态、AdamId、队列项和单调接收时刻；SMTC `Position`/`LastUpdatedTime` 仅作对照。
- 检查暂停、恢复、回退、前跳、重复播放、切歌和长时间播放；验证原生多 getter 快照的一致性。
- 测量相对可听输出的偏差、抖动和 seek 恢复时间。若原生缓存字段不足，继续关联真正的 active audio-engine 对象。

验收：暂停不走字；seek 能立即重定位到目标附近；恢复不会长期落后或反复拉回；精度结论由测量记录支撑。当前不预设已经达到某个毫秒指标。

这三批应各自形成可演示的结果，再评估是否有必要扩展多来源或重新设计播放入口。原生客户端调研调整了实施的前置条件：身份来源应从 SMTC/search 改为已验证的 Apple 原生 `AdamId`；精确时钟仍需按第 6 节的实时实验验收。

## 9. 复现实验

### 原生客户端探针

身份探针支持已核对的 Apple Music `1.1540.23042.0 x64` 和 `1.1792.39682.0 x64`；下方旧 `--engine` 方式仍只支持前者。版本或 ABI 不符时应停止探测，不要移除版本门禁硬试。以下命令使用 Python、临时 Frida 附加并输出 JSON Lines，不发播放命令。新版本媒体时钟采用原生回调采集，工具见[后续报告](./native-playback-followup.md)。结束会卸载探针并 detach。PID 每次启动可能变化，勿照抄历史 PID。

```bash
python -m pip install -r examples/native-research-requirements.txt
# 先确认当前 AppleMusic.exe 的 PID
python examples/native_player_probe.py --pid <AppleMusic_PID> --samples 24 --interval 0.1
# 候选 AVFoundation getter 观察；这里应传 AMPLibraryAgent.exe 的 PID
python examples/native_player_probe.py --engine --pid <AMPLibraryAgent_PID> --samples 12
# 用本进程的空 Media Foundation 实例解析 getter ABI；不播放音频
python examples/resolve_media_engine_abi.py
```

原生快照并非原子读取多个属性：切歌时需要前后验证 AdamId/队列项，避免身份与位置交叉。`received_unix_ms` 是注入脚本采样期间的 `Date.now()`，不是 Apple 字段更新时间，也不是宿主收到响应的单调时间锚点。当前探针只用于研究，不是生产级桥接。

### 在线歌词与 SMTC 对照

需要当前机器已有可读取的 `amlyric login` 会话。输出为 JSON Lines。

```bash
# 当前 SMTC 元数据、搜索候选，以及指定 ID 的两种歌词接口
cargo run --locked --example research_probe -- 1736268194 1736268216

# 不依赖当前播放曲目，比较两份同 ISRC、不同时间轴的资产
cargo run --locked --example research_probe -- --no-current 1736268194 1742057775

# 加入本地化参数/header 对照，以及约两秒的时间线采样
cargo run --locked --example research_probe -- --no-current --localized --timeline 1736268194
```

诊断程序复用了现有会话、目录 token 与解析代码，以便复现正式链路的问题；它不是要替代生产网络层或实现完整 TTML 规范。段落正文诊断只比较当前简单段落顺序和文本事件，不是完整的实体/背景声部规范化器；原始 TTML 相等检查是直接字符串比较，结论独立于这些诊断限制。

## 参考资料

- 本机私有接口证据：[原生 WinMD 接口、slot 与文件 hash](./2026-10-29-native-metadata.json)、[原生播放中快照](./2026-10-29-native-player.jsonl)、[原生暂停快照](./2026-10-29-native-player-fast.jsonl)、[另一曲目的原生位置与候选引擎观察](./2026-10-29-windows-engine-experiment.json)。这些来源限定于本报告记录的版本，不是 Apple 兼容性承诺。
- Windows 引擎候选：[本地 IMFMediaEngine ABI](./2026-10-29-media-engine-abi.json)、历史解析探针 `examples/resolve_media_engine_abi.py`（提交 `3b44786`）。另有 [AVFoundation 短时观察](./2026-10-29-native-engine-observer.jsonl) 和 [MF 引擎空观察](./2026-10-29-mf-engine.json)；零命中只表示该观测窗口没捕获候选函数，不能证明真实引擎类型。

- **S1** Microsoft：[SMTC media properties](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessionmediaproperties)。公开属性列表，无 catalog songId / ISRC / URL。
- **S2** Microsoft：[SMTC timeline properties](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessiontimelineproperties)。Position 与 LastUpdatedTime 的对应关系。
- **S3** Microsoft：[LastUpdatedTime](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessiontimelineproperties.lastupdatedtime)。时间为 UTC。
- **S4** Apple：[Songs.Attributes](https://developer.apple.com/documentation/applemusicapi/songs/attributes-data.dictionary)，[Song](https://developer.apple.com/documentation/musickit/song)。本次通过对应 DocC JSON 读取属性定义；ISRC、hasLyrics 的含义不保证逐字资产。
- **S5** MusanovaKit：[MusicLyricsRequest.swift](https://github.com/rryam/MusanovaKit/blob/1ead3053f3c69428a7caf28335b7b72902095dc0/Sources/MusanovaKit/Lyrics/MusicLyricsRequest.swift)。固定检查版本 `1ead3053f3c69428a7caf28335b7b72902095dc0`。
- **S6** LyricaAME-py：[api.py](https://github.com/Wilooper/LyricaAME-py/blob/2c451ae66ee4dddf9463e35221b34a05c419873a/applelyrics/api.py)。固定检查版本 `2c451ae66ee4dddf9463e35221b34a05c419873a`。检查接口与参数，没有复制代码或运行该项目。
- **S7** AMLL：[TTML parser](https://github.com/amll-dev/applemusic-like-lyrics/blob/5fee356362353dbb24ce9bea3a62536478040de7/packages/ttml/src/parser.ts)。固定检查版本 `5fee356362353dbb24ce9bea3a62536478040de7`，用于核对格式复杂度。
- **S8** Microsoft：[UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/entry-uiauto-win32)。UI 信息访问能力，不承诺某个应用的歌曲身份字段。
- **S9** Apple：[MusicKit](https://developer.apple.com/musickit/)。MusicKit Web 的自有网站播放定位。
- **S10** DefinitelyTyped：[MusicKit.Player.d.ts](https://github.com/DefinitelyTyped/DefinitelyTyped/blob/master/types/musickit-js/MusicKit.Player.d.ts)，[MusicKit.MediaItem.d.ts](https://github.com/DefinitelyTyped/DefinitelyTyped/blob/master/types/musickit-js/MusicKit.MediaItem.d.ts)。本次读取的社区类型声明，作为字段证据，不当作外部原生播放器支持承诺。
- **S11** floating-lyrics-wam：[README](https://github.com/BeteixZ/floating-lyrics-wam/blob/c07b86b1f2fd1da1f510410519a18a510dbd6cd3/README.md)，[TTML parser](https://github.com/BeteixZ/floating-lyrics-wam/blob/c07b86b1f2fd1da1f510410519a18a510dbd6cd3/src/AppleMusicLyrics.Core/Parsing/TtmlLyricsParser.cs)。固定检查版本 `c07b86b1f2fd1da1f510410519a18a510dbd6cd3`；核对来源选择、降级和 lyricOffset 等处理。
