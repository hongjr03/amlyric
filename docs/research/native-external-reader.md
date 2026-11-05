# 进程外读取现有 Player 模型

当前默认路径是 `playback/native::Client → 同一个 Rust exe 的内部 worker → ReadProcessMemory`，不再需要 Python。版本布局、只读权限、扫描预算和快照复核由 Rust 实现，见[架构](../architecture.md)和[重构验证](../validation/refactor.md)。旧 Python 读取器保留于提交 `a1837b5`；旧 `native_bridge.py` / `native_player.js` 及一次性注入探针最后保留于提交 `3b44786`。应用不导入 Frida，不调用目标进程中的函数，不创建远程线程，也不写入目标进程。

此改动恢复原生身份和现有歌词的读取，避开此前崩溃涉及的注入与卸载流程。旧 Frida 崩溃的具体原因仍未查明；当前方案没有修复旧注入机制，而是从运行应用的路径中移除了它。

## 布局依据

只支持 `AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa`，`AMP.Services.dll` SHA-256 为 `88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4`。旧注入读取器核对过的其他版本没有自动继承到外部布局白名单。

先从磁盘 DLL 的 MSVC RTTI 中定位 `winrt::impl::produce` 接口 vtable，再反汇编 ABI getter 和内部 getter，核对实际字段。类型表见 [reader-vtables.json](2026-11-03-reader-vtables.json)，getter 反汇编见 [reader-getters.json](2026-11-03-reader-getters.json)，工厂构造和内部字符串/歌词 getter 见 [reader-internals.json](2026-11-03-reader-internals.json)。以下偏移相对于相应接口指针，不是 C++ 实现对象首地址。

| 对象/字段 | vtable RVA 或字段偏移 | 依据 |
|---|---|---|
| `IPlayerStatics` 工厂 | vtable `0xb3ba28`，Current `+0x8` | 工厂构造器将接口放在实现 `+0x18`；Current 内部 getter 读取实现 `+0x20` |
| `IPlayer` | vtable `0xb3b788` | RTTI、构造器、getter |
| Player.NowPlayingItem | `+0x28` | slot 6 |
| Player.PlayerState | `+0xf8` | slot 7 |
| `INowPlayingItem` | vtable `0xb3bcb8` | RTTI |
| 当前项队列 ID / 描述符 | `+0x98` / `+0xa0` | slot 45；secondary descriptor-driven 接口 getter |
| 当前项标题 / 艺人 / 专辑 | `+0x110` / `+0xb8` / `+0xc0` | slots 19 / 7 / 8 的 HSTRING getter |
| 当前项位置 / 时长 | `+0x158` / `+0x160` | slots 30 / 31，100ns 整数 |
| 当前项 LyricsInfo | `+0x1e8` | slot 46 |
| `IPlayerState` | vtable `0xb3c560` | RTTI |
| paused / 播放状态相关布尔值 | `+0x28` / `+0x29` / `+0x2a` | slots 24 / 25；按原 IsPlaying 分支表达式读取 |
| `IContentDescriptor` | vtable `0xb0ffd8`，AdamId twins `+0x70` | slot 21 和内部 UTF8/UTF16 转换路径 |
| `ILyricsInfo` | vtable `0xb3bba0` | RTTI |
| 歌词状态 / 来源 / 现有 HSTRING | `+0x30` / `+0x34` / `+0x38` | slots 6 / 7 / 14；内部 TTML getter 仅在状态 3 返回字符串 |

AdamId 存在 UTF8/UTF16 两种缓存形式。读取器仅复制已经存在的形式，不触发原 getter 的懒转换。HSTRING 按该版本原 getter 所使用的头部布局读取，限制长度并前后核对头部。

## 根对象与快照

只使用 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`。扫描已提交且可读写的私有内存，寻找经二进制验证的工厂 vtable；不扫描音乐正文来推断身份，也不选任意 NowPlayingItem 作为当前项。

扫描按每次最多 64 MiB / 约 350ms 的批次执行，累计上限 2 GiB。扫描完成前只返回过渡状态，完成后重新核对所有候选工厂与 Current 类型，只有恰好一个有效根才接受。未知版本在打开读取句柄前拒绝，并封禁该 PID，直到进程变化；暂时读取失败退避重试。

每份快照沿工厂 Current、Player.NowPlayingItem、当前项描述符读取 AdamId，歌词也来自该当前项。复制完成后复核各对象类型、所有身份边、队列 ID、歌曲 ID、状态和文本句柄。发生变化或指针不可读就整份丢弃，重新寻找根；不会发布部分字段与上一曲歌词组合的结果。

外部读取无法持有客户端 COM 引用，也无法把多个字段读成客户端内部的原子事务。前后校验可拒绝观测到的变化，但不构成排除所有地址复用/ABA 情况的数学保证。版本更新、对象布局变化或权限不足都应表现为源不可用。

## 退出与影响范围

worker 只拥有自身进程中的只读进程句柄。EOF 或 stop 关闭它；Rust 父进程保留原有有界退出等待。无需在播放器中卸载脚本或等待媒体线程回调。即使 helper 异常退出，也没有需要从 Apple Music 中移除的注入代码。

以下为迁移前 Python helper 的历史验证：实际启动了悬浮窗并发送正常 WM_CLOSE，之后悬浮窗与 Python helper 都已退出。Apple Music 与 Agent 保持原 PID、响应状态和暂停位置。进程/结构输出见 [external-reader.json](../validation/external-reader.json)、[正式 status](../validation/external-reader-status.jsonl)和[关闭记录](../validation/external-reader-overlay-close.json)。没有保存歌词正文、凭据或完整事件载荷。

## 已验证与尚未验证

本机读到 AdamId `1795425000`、队列项 `21164`、位置 `67983ms`、时长 `275893ms`，TTML 长度 5126；Rust 正式链路解析为 24 行 Line 歌词，状态 ready。新增测试覆盖读取歌词时身份或歌词状态变化、对象被回收复用、多个根、未知二进制、进程替换及退出清理。

实测时播放器处于暂停状态，未发送播放控制。未将这次实测计作播放推进、自然切歌、seek、关闭 Apple Music UI、长时间运行或可听同步通过。当前位置仍是客户端缓存字段，本地插值与停滞保护不改变它的来源；引擎时间及其与 AdamId 的直接绑定仍未解决。
