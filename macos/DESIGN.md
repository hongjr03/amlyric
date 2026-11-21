# amlyric macOS 版设计

macOS 端通过本地 Swift Package（`macos/`）与 Rust `crates/ffi` 静态库（`libamlyric_ffi.a`）组合运行：底层所有 TTML 解析、时间轴防抖、ΔE00 音色、FFT 频谱包络、鼓点流体计算（Aurora）及多声部卡片排版与 Windows 端共用同一份 Rust 代码，上层 AppKit 与 CoreAudio 负责呈现 macOS 原生窗口。

## 共享 Rust 核心与原生职责划分

| 模块 | 来源 | 说明 |
| :--- | :--- | :--- |
| TTML 解析 / Clock / Cover 音色 / `Plan` 排版 | Rust (`crates/core` → `crates/ffi`) | Swift 提供 `CoreText` 测量回调，Rust 返回所有气泡几何体、透明度、voice tint 与卡拉 OK 进度 |
| 鼓点流体背景（Aurora） | Rust (`amlyric_background_*`) | `CoverImage.decode` 将 128×128 封面传给 `Background.setCover`；每帧仅在动画或切歌未收敛时调用 `background.render(128, 107)` 生成共享背景纹理，`MeshRenderer.paint` 对各气泡按全局坐标裁剪 |
| 频谱与鼓点探测 | CoreAudio Tap → Rust FFT | `MusicAudioTap` 采集「音乐」进程音频流（失败时不伪造假动画），送入 4096 点 FFT 输出 5 浮点 `[low, mid, high, flux, kick]` |
| 圆角玻璃边缘 | `BubbleView` (CoreGraphics) | 每个置顶非激活 `NSPanel` 内部在气泡与封面边缘绘制 1px 顶部高光（白 13% → 3%）玻璃内描边 |
| 歌词渲染与擦拭 | CoreText (`TextRenderer`) | 在气泡内居中布局并通过底层弱光文字与上层高亮裁剪实现擦拭 |

## FFI 契约锁定

- 头文件 `macos/Sources/CAmlyric/amlyric.h` 为指向 `../../crates/ffi/include/amlyric.h` 的符号链接，由 `cbindgen`（`usize_is_size_t = true`）从 Rust 源自动校验与生成。
- 背景推进返回是否仍处于动画活跃状态（`Bool`）；当歌曲暂停且鼓点脉冲与跨帧淡入完全收敛时，视图停止重绘静态背景位图。

## 只读与交互原则

- 播放器信息通过 Apple Events / ScriptingBridge 只读采集当前曲目、状态与本地 `MP4 cnID` 或客户端磁盘歌词缓存，不注入、不控制「音乐」播放行为。
- 悬浮卡片无标题栏、不抢占焦点，全屏应用前置且设置开启时自动退避隐藏并停止音频 Tap；拖拽以窗口组左/上锚点绝对坐标计算并做像素对齐（`PlacementSnap`），避免微小抖动。
