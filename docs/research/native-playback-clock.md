# 播放期间重试：原生进度、WASAPI 与 AVFoundation

本文保留实验时的结论与命令。所述一次性研究工具已从工作树删除，可用 `git show 3b44786:<路径>` 查看；当前运行方式见[README](../../README.md)。

2026-10-29，Apple Music `1.1540.23042.0 x64`。用户开始播放后，在 AppleMusic PID 46196 与 AMPLibraryAgent PID 50744 上采样。PID 只描述这次运行。结论限于本版本、所观察的播放窗口。

**后续更新：** 客户端升级至 `1.1792.39682.0` 后，原生 C 回调已捕获正常播放与暂停/恢复的媒体时间，原生 TTML 也出现 Word 样本；外部 COM 激活和连接成功但未收到播放事件。详见[新版本原生时钟与外部 COM 实验](./native-playback-followup.md)。下文保留旧版本的失败与证据，旧工具的版本限制仍适用。

**本轮定位到了实际使用中的输出时钟和媒体时间 getter，但没有完成可靠的逐字同步桥接。** WASAPI 设备时间不能直接充当歌曲时间；AVFoundation 的被动 CMTime 已成功读到，而从探针线程主动查询失败，当前工具已移除这种调用。

## 原生位置确实是间歇更新的字段

《夜晚出生的孩子》的原生 `AdamId=1446241539`、队列项 `21123`。约 100ms 间隔采样 60 次，覆盖 5.994 秒，位置从 `23.625s` 到 `29.585s`，只有 13 个不同位置值。不能通过提高读取频率消除字段更新时间间隔。

对 `CurrentPosition` getter 的反汇编定位到字段访问；短时硬件写断点记录到 `AMP.Services.dll+0x2b6747` 写入。上游从 `time.currentTime` 取数，转换成毫秒，再乘 `10000` 写成 WinRT TimeSpan。写入栈经过 CoreMessaging 调度。也就是说，UI 对象接收的时间数据经过了调度与转换；它不是每次读取时查询音频设备。

证据：[原生采样](./2026-10-29-native-playing-retry.jsonl)、[字段写入栈](./2026-10-29-position-writer.json)、[更新函数](./2026-10-29-position-update-disassembly.json)。写断点只观察这一媒体字段，没有扫描其他内存。

## 真正命中的音频输出链路

先前短时观察的 AVFoundation/CoreMedia 导出函数在本轮最初窗口仍为零调用。随后从本机一个**未初始化、未播放**的 IAudioClient 解析 `GetCurrentPadding` 的实现地址，在 Agent 的相同系统 DLL 上观察到：

```text
AMPLibraryAgent.exe
  → CoreAudioToolbox.dll
    → AUDIOSES.dll / IAudioClient.GetCurrentPadding
```

3 秒内记录到 600 次调用；计数含内部重复进入，不等于 200 个独立音频周期。调用栈来自 CoreAudioToolbox 的实际输出线程。探针保留该已有 IAudioClient 引用，使用公开的 `GetService(IID_IAudioClock)`、`GetFrequency` 和 `GetPosition` 读取时钟，没有读取音频缓冲。

在《stay》，`AdamId=6763656880`，约 6.2 秒的并行采样中，119 个有效设备时钟样本连续前进。频率是 `384000` 个设备位置单位/秒，**不能把这个数解释成音频采样率**。GetPosition 同时返回 100ns 单位的 QPC 时间戳。宿主记录 `perf_counter_ns` 前后界限，两个 RPC 的往返耗时中位数约 1.62ms。

设备秒数减原生缓存位置的差值为：最小 15.46ms、中位 153.17ms、最大 290.54ms。这只是这段稳定窗口中两个读数的差值，**不是相对可听输出的误差，更不是时钟精度指标**。

证据：[输出调用栈](./2026-10-29-audio-client-traces.json)、[并行采样](./2026-10-29-native-wasapi-paired.jsonl)。

## 切歌直接否定“设备秒数就是歌曲秒数”

约 38 秒的采样记录了 15 个不同原生 AdamId。探针没有发送切歌或任何播放控制，不能从采样判断每次变化的外部触发原因。

- 《stay》结束附近，旧音频流停在约 `148.49s`，引用仍然可查询。
- 新音频流开始计时。在《七楼》之后多次曲目变化中，它持续累加，没有每首回零。
- 到《频率(苏打绿版)》约 `13.779s` 时，这个设备流已累计 `32.289854s`；旧流仍停在 `148.49s`。
- 过渡中还记录到旧 AdamId 配合零位置的快照。现有多 getter 采样不是原子的，不能据此认定它们共同描述同一时刻的媒体项。

所以不能选“最新流”“正在走的流”就直接用其绝对时间驱动歌词。必须建立当前媒体项、seek/切歌后的媒体时间和输出流时间之间的锚点关系；跨曲、暂停、缓冲、输出设备变化时还需重建。

证据：[过渡采样](./2026-10-29-native-wasapi-transition.jsonl)。

## 已追到正在使用的 AVFoundation 媒体时间

沿 Agent 生成 `time.currentTime` 的代码进一步追踪，观察到运行时使用的 C++ 播放器实现发生变化：

- 一种实现的 getter 为 `AMPLibraryAgent.exe+0x54dc98`，只读缓存字段；它的写入栈进一步落到内部播放控制更新函数。
- 后续实现的 getter `+0xa80b20` 转发到子对象 `+0xaee44c`，再经 `+0xaf70dc`、`+0xb460dc`、`+0xb46138`，最终通过 IAT 调用 `AVCFPlayerItemGetCurrentTime`。

这里的 RVA 仅说明本轮怎样追到调用，不能跨版本使用。运行时实现不同是观察结果；是否由媒体格式、下载/流播或其他设置选择，本轮未查明。

被动 hook 在约 2.2 秒内记录到 **32 次 `AVCFPlayerItemGetCurrentTime`**。返回 `CMTime` 的 timescale 为 `1000000000`，例如：

```text
205.184544739s
205.199664739s
205.200152939s
205.200244339s
```

这些是应用自己在调用线程上取得的媒体时间，不是从 SMTC 插值出来的。此前零命中只是观测窗口的结果，不能泛化成 Apple 不用 AVFoundation。纳秒 timescale 也不意味着纳秒级音频同步准确度。要把该时间用于歌词，仍需确认 active player item 和原生 AdamId 的直接关联、时间跳变以及输出延迟。

证据：[实际 getter 观测](./2026-10-29-avfoundation-active.jsonl)、[Agent 的时间生成调用栈](./2026-10-29-agent-time-traces.json)、[最终时间函数反汇编](./2026-10-29-agent-engine-position-disassembly.json)。

## 主动查询失败与后续异常

实验曾临时保留被观测到的 AVCFPlayerItem，并从 Frida 的 RPC 线程调用其 getter。第一次尝试抛出 `frida.RPCException: Error: system error`。随后原生快照持续显示 `playing=true`，但位置停留在 `267.827s`；短时被动观测也不再命中 getter。进程仍存在且 Windows 的 Responding 标记为 true，这不能证明其媒体线程健康。

这两项异常在时间上相邻，**不能排除探针对播放链路造成影响，也尚未证明因果或根因**。不能声称“getter 只读，所以在任何线程调用都安全”。后续增加 COM 初始化的短窗口没有捕获到新调用，也不能证明初始化已解决问题。

所有临时 hook、硬件断点与附加 session 已结束。主动私有 getter 调用及 CF 对象保留已从现有探针移除；当前 AVFoundation 探针仅在应用原有调用的返回处读取 CMTime，并记录 QPC 前后界限。没有重启播放器或发播放命令。

证据：[主动查询失败前的部分记录](./2026-10-29-native-avfoundation-paired.jsonl)、[后续位置不变的记录](./2026-10-29-native-avfoundation-com-paired.jsonl)、[最终被动检查](./2026-10-29-native-avfoundation-passive.jsonl)。当前被动探针的语法与附加已验证；最终检查零命中，**尚未在恢复正常播放后验证新版的 QPC/CMTime 配对输出**。

后续应先在可恢复的独立实验中验证原生调用线程/调度要求，或保持被动观测并建立时间锚点；避免从探针线程直接调用私有媒体 getter。实际音频对齐、seek 和暂停/恢复验收仍未完成。

## 复现工具与摘要

[结构化结果](./2026-10-29-playing-retry-results.json)包含样本数、时钟差值、文件 hash 和失败边界。

实验时的 `examples/native_timing_probe.py` 同时采集原生身份、位置和所选时钟；`examples/native_wasapi_probe.js` 查询已观察到的公开设备时钟；`examples/native_avfoundation_probe.js` 被动观察客户端自己的私有 getter 调用。后两者由 Python 在校验目标二进制后启用。源码保留于提交 `3b44786`。

```bash
# PID 按当前运行进程替换；输出文件必须不存在，防止覆盖旧实验
python examples/native_timing_probe.py --player-pid <AppleMusic_PID> --agent-pid <Agent_PID> --samples 120 --interval 0.05 --output <new-wasapi.jsonl>
python examples/native_timing_probe.py --player-pid <AppleMusic_PID> --agent-pid <Agent_PID> --avfoundation --samples 120 --interval 0.05 --output <new-avfoundation.jsonl>
```

本轮实验时生产 Rust 链路尚未接入这些探针。后续已接入原生客户端模型与逐字歌词，见[当前实现](../../README.md)；本报告的 Agent/WASAPI/AVFoundation 探针仍仅用于研究。

参考：[IAudioClock::GetPosition](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getposition)、[IAudioClock::GetFrequency](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getfrequency)、[IAudioClient::GetService](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-getservice)。
