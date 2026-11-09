# Apple Music 升级兼容与 agent IPC 调查

2026-11-09。目标：判断“每次升级就不可用”能否用更稳的通道解决。本页记录实测证据与结论，工具为
`examples/agent_ipc.rs`（只读诊断，已移除所有会改变 agent 状态的操作）。

## 一、升级本身不是逆向的问题

本机当时安装 `AppleInc.AppleMusicWin_1.1792.39942.0_x64__nzyj5cx40ttqa`，旧 profile 钉的是
`1.1792.39682.0`。逐项对比：

| 检查 | 结果 |
| --- | --- |
| `AMP.Services.dll` 里 19 个已记录 getter 的 RVA | 19/19 逐字节一致 |
| vtable slot → getter 映射（Player / NowPlayingItem / PlayerState / LyricsInfo / ContentDescriptor） | 全部一致 |
| `AMPLibraryAgent.exe` 的 53 个 `IAMPLibrary` 方法指针 | 53/53 一致 |
| `iertutil.dll` 的 URI getter RVA | 一致 |

只把 profile 里两个 SHA-256 换成新值（`AMP.Services.dll`、`AMPLibraryAgent.exe`），程序就在新版本上
正常工作（`phase=ready`、`native_artwork=true`、位置推进）。**这次升级的“挂”来自包名与哈希白名单，
不是代码布局变化。** 结论：布局应当从客户端随包发布的元数据派生，而不是人工钉死。

## 二、agent 的 COM/WinRT 通道是单租户的

`AMPLibraryAgent.exe` 通过 `AMPLibraryAgent.Proxies.dll` 暴露 `AMP.Core.AMPMusicLibrary : IAMPLibrary`
（47 个方法）。ABI 可从随包的 `AMP.Core.winmd` 完整读出，不需要反汇编：

```
Setup(uint32, uint32&) -> int32
RegisterLibraryClient(string, uint32) -> RegisterClientResult{clientID, persistentMachineID, status}
add_PlaybackEventHandler(PlaybackEventDelegate)            Invoke(uint32 event, string payload)
add_PlaybackEventWithCallbackHandler(...WithCallbackDelegate)
                                                          Invoke(uint32 requestId, uint32 event, string payload)
PlaybackEventResponse(uint32 requestId, string response)
MediaAppStarting(AMPLibraryAppKinds) -> string             // 1 = Music
MediaAppExecAgentCommandAsync(string) -> IAsyncOperation<string>
get_Version / get_ServerInfo / get_ServerProtocolVersion / get_State / get_ClientID
```

实测（客户端在运行、音频在播放）：

| 步骤 | 结果 |
| --- | --- |
| 激活 `CoCreateInstance(68E7097C-…)` + QI `IAMPLibrary` | 成功 |
| `get_Version` / `get_ServerProtocolVersion` | `1.1792.39942.0` / `1-1.7.0-23-3b720f54f27ca376` |
| `Setup(pid)` | 成功，返回 agent pid，`State` 0 → 1 |
| `RegisterLibraryClient("amlyric", pid)` | 成功，`clientID=36468`、`status=0` |
| `MediaAppStarting(Music)` | 返回 `{err = 9039}` |
| `MediaAppGetLibraryInfoAsync` | 调用成功，但 operation **永不完成** |
| `add_PlaybackEventHandler` / `…WithCallback` | 返回 token，**15 秒内 0 事件**（音频在播放） |
| UI 侧 WinRT 类跨进程激活（`IPlayer` / `INowPlayingItem` / `ILyricsInfo` / `IContentDescriptor` / `IArtwork`，IID 取自 `AMP.Services.winmd`） | 全部 `0x80040154 REGDB_E_CLASSNOTREG` |

agent 二进制内的字符串给出原因：

```
**ERROR**: MediaAppClientStarting() - Attempt to start a second instance of media app for clientID:%u! mediaAppState:%d
**ERROR**: MediaAppGetLibraryInfo() - MediaAppState for clientID:%u is not started! state:%d
**ERROR**: MediaAppExecuteAgentCommand() - MusicAppConnection is not running! appKind:%d
```

**结论：播放事件、agent 命令、媒体域全部绑在“媒体应用”这一个槽位上，而槽位被正在运行的 UI 持有。**
`RegisterLibraryClient` 只拿到库客户端身份，拿不到播放数据。因此不能用 agent IPC 取代观察 UI 进程，
也不能用它触发歌词抓取（命令 5028 属于媒体应用通道）。

## 三、同时排除的其它来源

- `PlayQueueState.plist` 含精确 `desc.identifiers.storeAdamID` 与 `feedList.currentTargetIndex`，但只在
  队列变更/退出时写：实测文件停在三天前，`currentTargetIndex` 指向的曲目不是正在播放的那首。
- SMTC 位置是整秒且更新不连续（约 1.02s 一跳、步进 1000ms），与原生位置插值相比中位偏差 948ms、最大
  1.9s。只能作诊断。
- 客户端原生位置字段本身约 1 秒更新一次（步进 1016–1031ms、毫秒精度），这是 Apple 自己的节奏；
  `INowPlayingItem` 上没有更细的时钟。

## 四、由此确定的实现方向

1. 布局运行时派生：`AMP.Services.winmd` 给接口方法序（即 vtable slot），DLL 的 MSVC RTTI 给 vtable，
   getter 反汇编给字段偏移；结构不一致就报错而不是猜。见 `crates/playback/src/native/{image,metadata,layout}.rs`。
2. 时钟按“变化即重锚”，采样时刻取相邻两次观测的中点，把误差限制在半个轮询间隔。
3. 删除 UI Automation 预热（点歌词按钮）：不再改动客户端界面。客户端没抓过歌词时只显示封面，
   `status` 的 `lyric_source` 会说明来源。
4. `amlyric doctor` 打印派生到的 vtable 与字段偏移，升级后一条命令即可判断是布局变了还是别的问题。
