# 客户端歌词按需加载

本轮只读调查支持用户描述的按需加载行为。**已经找到客户端主动请求歌词的内部链路，尚未完成能从外部请求并让原生当前项回填 TTML 的方案。** 正式程序继续读取当前原生资源；这轮没有接入主动请求，也没有恢复独立账号或 HTTP 补词。

## 现场样本

报告时的原生 AdamId 为 `1535521679`、queue ID 为 `21811`。连续状态观察中封面存在、播放位置继续更新，但当前项没有 TTML。随后可选缓存审计枚举到 31 份歌词响应，其中没有资源 ID 与此原生 AdamId 精确匹配的响应；审计前后原生身份一致。这只能说明本次有界枚举未发现该资源，不能证明所有位置都不存在。

未点击歌词页、发送播放控制、修改客户端内存或输出歌词正文。该样本没有完成同一首歌“关闭歌词页 → 打开 → 取得歌词”的受控对比，不能据此把每次缺失都归因于歌词面板。

## 静态证据

安装包 `AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa`，`AMP.Services.dll` SHA-256 `88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4`。可复查的有界反汇编见 [lyrics-demand-layout.json](lyrics-demand-layout.json)，生成工具为 [lyrics_request_layout.py](../../examples/lyrics_request_layout.py)。工具先核对哈希，再读取固定范围和包清单；不加载 DLL、不附加进程、不执行远程方法。

1. `LyricsViewModel::NowPlayingItem` 在 RVA `0x48c3ed` 检查取出的 LyricsInfo 指针，非空时跳过请求；空时引用“NowPlayingItem changed and we don't have LyricsInfo. Requesting from Player...”诊断文字并发起调用。
2. 调用经 `0x47b10c` 包装器选择 `0x3c85ac`，后者跳到 vtable `+0x188`，即 slot 49。现有 WinMD 定义为 `GetNowPlayingLyricsAsync`；Player vtable 中该槽确实指向 `0x2d4a74`。
3. NowPlaying 请求协程在 `0x2d437b..0x2d4443` 建立并运行 `GetLyricsAsync` 协程 `0x2d29e4`。这依赖已有 Player 与内容描述对象。
4. `GetLyricsAsync` 先取得现有 playback service；没有服务时走明确的错误分支。随后构建请求，在 `0x2d2ed6` 传入命令 `0x13a4`（5028），调用发送包装器。
5. 命令名分派表把 5028 精确映射到 `GetLyrics`。发送协程检查已有 `mediaAppClient`，缺失时返回错误；它会序列化命令并进入既有客户端通道。

这些证据支持“歌词视图在缺少歌词信息时会主动请求”，也说明外部只读内存采样本身不会触发该请求。它们不证明唯一触发点是歌词面板，也不证明请求总能获得 Word TTML。

## 外部触发的剩余边界

包清单注册的是 `AMPLibraryAgent.exe` 的 `AMP.Core.IAMPMusicLibrary` COM server；Player 的 slot 49 不是已证实可跨进程取得的对象。已有 [WinMD 元数据](2026-10-29-native-metadata-1.1792.json) 中，Library 接口含 `MediaAppExecAgentCommandAsync`，因此仍有继续沿正式本地 IPC 研究的方向。现有 [COM 调查](native-playback-followup.md) 仅证实观察器自己的 Setup/Cleanup 和代理激活；未建立实际媒体客户端注册、命令回调及结果回填。

需要继续证明：观察器怎样以自己的身份连接到正确播放客户端、命令 5028 的完整信封和响应协议、请求针对哪个当前项，以及响应是否会写回 Apple Music 的当前 `LyricsInfo`。仅知道方法名或命令号不能解决这些问题。即便另一个客户端连接能获取歌词，也不能假定 Apple Music 的原生当前项会同步更新。

本轮没有尝试伪装 AppleMusic PID、调用目标进程 vtable、注入线程或自动打开歌词页。未验证的 IPC 命令未进入生产轮询。当前缺少 TTML 时只保留封面；`status` 仍保留 `no_lyrics` 诊断状态，便于区分资源状态与界面呈现。
