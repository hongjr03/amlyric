# 新版本原生时钟与外部 COM 实验

本文保留实验时的结论与命令。所述一次性研究工具已从工作树删除，可用 `git show 3b44786:<路径>` 查看；独立健康观察 `examples/playback_health.rs` 继续保留。当前实现见[README](../../README.md)。

**后续状态：** 更多播放路径已取得十六进制 plist 时间事件，但发生故障模块为 `frida-agent.dll` 的宿主崩溃，自动注入现已暂停。最新证据见[原生时间获取与延迟调整移除](./native-time-current.md)。

本轮实际采样跨至 2026-11-03 UTC。部分证据目录沿用 `2026-10-29` 前缀，日期应以记录中的时间为准。Apple Music 已升级为 `1.1792.39682.0 x64`；旧版本报告见[原生播放时钟](./native-playback-clock.md)。本文记录实验当时的状态；随后已接入客户端模型、TTML 与逐字渲染，见[当前实现](../../README.md)和[实现验证](../validation/README.md)。Agent 引擎时钟与外部 COM 尚未接入。

**目前可以直接读取原生 songId，也在部分播放路径被动取得媒体 CMTime；还没有取得完整、可靠的身份与媒体时钟桥接。** 外部 COM 的激活、连接初始化、订阅和清理都成功，但观测窗口内没有事件，不能据此宣称免注入方案已成立，也不能判定该方案不可能。

## 版本与安全边界

升级后的 WinMD 确认多个 IID 改变，`IContentDescriptor` 新增 `IsConcert` 后 `AdamId` 从 slot 20 移到 21。旧 hash 门禁在第一次新版本尝试中拒绝安装 hook；重新提取元数据与反汇编后才增加新版本 profile。证据：[元数据](./2026-10-29-native-metadata-1.1792.json)、[CMTime ABI](./2026-10-29-avfoundation-1.1792-abi.json)。

此前从探针 RPC 线程主动调用私有媒体 getter 抛出 system error，随后出现进度停滞，用户还报告关闭 UI 后继续播放；当时已结束 AppleMusic 和 Agent 两个进程。探针干扰不能排除，根因尚未证明。新实验不重试该主动调用，不保留 CF item。

媒体调用线程上的新采集器是 CModule 原生回调：只复制应用原有调用的数据和 QPC 到有界内存，工作线程再解析。一次性辅助进程先验证 ABI、写入、过滤、卸载、响应和正常退出；辅助进程阶段暴露并修复过 CModule 只读全局区、原子符号以及指针转换问题。没有读取 PCM、凭据或导出歌词正文。

## 原生身份与歌词

新版本 `Player.Current → NowPlayingItem → ContentDescriptor.AdamId` 实测成功。《stay》返回 `6763656880`、队列项 `21322`，位置由 `55.928s` 到 `58.999s`；原生 `LyricsInfo.GetTTML()` 此次是 **Word TTML，207 个 timed span**。因此不能再把“原生 TTML 只有行级”作为一般结论。证据：[新版本身份记录](./2026-10-29-identity-1.1792/native.jsonl)。

后续《频率(苏打绿版)》则是 Line TTML、零 timed span。歌词质量需检查实际结构；原生和 `/syllable-lyrics` 都不能承诺全曲库逐字覆盖。

## 被动媒体时钟

| 实验 | 媒体记录 | 独立状态检查与限制 |
| --- | ---: | --- |
| [trial 1](./2026-10-29-passive-trial-1/result.json) | 0 | 旧 hash 门禁拒绝，未安装 hook；不是 hook 后播放故障 |
| [trial 2](./2026-10-29-passive-trial-2/result.json) | 0 | 前中后进度观察通过，正常 detach |
| [trial 3](./2026-10-29-passive-trial-3/result.json) | 41 | 前中后进度观察通过，正常 detach |
| [trial 4](./2026-10-29-passive-trial-4/result.json) | 0 | 前中后进度观察通过，正常 detach |
| [暂停/恢复](./2026-10-29-passive-pause-resume/result.json) | 47 | 公共控制请求被接受，同一 item 暂停时保持、恢复后前进 |
| [播放中 seek 往返](./2026-10-29-passive-seek/result.json) | 0 | 控制被接受且播放继续，没有引擎数据证明 seek 重建锚点 |

trial 3 的一个 item 在一个线程上返回 `117.401132167s → 127.628184567s`，timescale 为 `1000000000`。getter 耗时中位约 0.0802ms、最大约 0.2038ms；这是调用耗时，不能解释为歌词同步误差。暂停实验《怪天气》中，同一 item 的时间在暂停时保持 `88.316729s`，恢复后前进。

SMTC 在这里仅提供独立的状态/进度健康信号。它不是歌曲身份或时间真值；短时间进度正常也不证明听感、关闭 UI 后的生命周期或长期稳定性正常。

## 无注入的外部 COM

工作序列：复制 Apple proxy DLL 到临时目录 → `DllGetClassObject(IPSFactoryBuffer)` → 当前实验进程 `CoRegisterClassObject`、`CoRegisterPSClsid` → packaged Agent 的 `IUnknown` 激活 → QI `IAMPLibrary`。注册仅在实验进程内，不写注册表，退出后删除临时副本。未注册代理时 QI 曾返回 `0x80040155`；注册后成功。证据：[初次成功](./2026-10-29-com-process-proxy.json)。

已核对 `IAMPLibrary` slot 30/31 是播放事件 add/remove；委托 `Invoke(uint32,HSTRING)`，IID `f0e209be-7fb1-5e1e-9879-b622ae7cca41`。输出只保留结构与允许的身份/时间字段。

- [8 秒订阅](./2026-10-29-com-events/events.json)：所有 COM 操作成功，State=0、ClientID=0，收到 0，丢弃 0，回调错误 0。
- [4 秒 Setup 后订阅](./2026-11-03-com-setup-events.json)：仅用观察器自己的 PID 调用 Setup；HRESULT 和独立返回 status 都为 0，返回已有 Agent PID 80536。State 从 0 变为 1，ClientID 仍为 0；收到 0。移除订阅和自己连接的 Cleanup 都成功，cleanup status=0。

WinMD 枚举定义 State 0=`eUnknown`、1=`eSetup`、3=`eStarted`；State 1 只证明连接初始化，不能解释为已启动播放客户端。反汇编表明 Setup 保存调用者 PID 并建立其存活监视，Cleanup 核对 PID；没有传入 AppleMusic 的 PID，没有调用 MediaAppStarting、RegisterLibraryClient 或 Agent 命令。证据：[vtable](./2026-11-03-com-vtables.json)、[方法](./2026-11-03-com-methods.json)、[生命周期](./2026-11-03-com-lifecycle-disassembly.json)。

本轮处于暂停状态，零事件不说明播放时或身份注册完成后一定没有事件；订阅成功也不说明该连接已加入当前客户端的事件路由。

## 已有客户端的事件入口

RTTI 与反汇编定位到 `AMP.Services.dll+0x1ac768` 的现有 PlaybackEventDelegate Invoke，参数是事件编号和 HSTRING；官方代码随后把数据复制到 DispatcherQueue。证据：[Invoke ABI](./2026-11-03-client-event-invoke-abi.json)。

先在一次性辅助进程（`examples/native_event_smoke.py`，提交 `3b44786`）验证同 ABI 原生采集器：成功捕获一条合成事件，提取身份与时间，过滤其他值，detach 后可响应并正常退出。

随后在 AppleMusic PID 580 安装短时被动观察，前后均独立检查状态；期间发起暂停状态下 seek `235s → 225s`。两次请求均返回接受，但客户端事件为 0，观测到的位置没有变化。结果只能判为 **暂停状态保留、无事件证据**，不能称 seek 生效或播放存活验证通过。工具为此将 paused verdict 与 advancing playback verdict 分开。

前后原生快照均为《频率(苏打绿版)》，`AdamId=1600847510`、队列项 `21442`、位置 `225.603s`、paused=true。这验证最终状态与原位置保持，没有证明中间 seek 实际发生。证据：[实验摘要](./2026-11-03-client-ipc-paused-seek/result.json)、[之前](./2026-11-03-native-paused.jsonl)、[之后](./2026-11-03-native-after-ipc-seek.jsonl)。

## 工具与剩余验收

- `examples/native_com_observer.py`（提交 `3b44786`）：新版本 hash 门禁的外部 COM 观察；`--setup-client` 是明确的连接初始化选项。
- `examples/native_passive_trial.py`（提交 `3b44786`）：独立 before/during/after 检查；默认观察 Agent CMTime，`--client-events` 切换为客户端已有事件入口，目标 PID 此时必须是 AppleMusic。`--allow-paused` 只验证暂停保留。
- `examples/native_clock_capture.js` 与 `examples/native_event_capture.js`（提交 `3b44786`）：分别为 CMTime 和 HSTRING 的有界原生采集。
- [playback_health.rs](../../examples/playback_health.rs)：SMTC 独立健康观察；可选的公共暂停/恢复和 seek 往返确实发送控制。暂停状态下恢复 seek 不增加经过时间；播放中恢复增加经过时间。

仍缺直接的当前 AdamId/队列项 ↔ active engine item 关联、无 AVFoundation getter 路径的覆盖、带引擎证据的 seek 锚点重建、设备变化/缓冲/下载媒体、长时间与 UI 关闭生命周期、以及可听输出参考测量。下一项有效实验应在用户实际播放且确认客户端回调被调用时，比较同一事件中是否携带身份与媒体时间；外部 COM 则继续静态查证客户端注册和事件路由语义。目前证据支持继续研究，尚不足以替换生产时钟。
