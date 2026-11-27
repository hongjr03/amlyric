# 架构设计

`amlyric` 将平台无关的核心引擎收敛在 Rust workspace 的 `crates/` 中，分别驱动 Windows 的纯 `wgpu` GPU 渲染前端和 macOS 的 Swift / AppKit 原生渲染前端。

## Workspace 分层

```text
          +---------------------+        +---------------------+
          | Windows src/app/    |        | macos/ Swift AppKit |
          | winit+wgpu+cosmic   |        | CoreGraphics/Text   |
          +----------+----------+        +----------+----------+
                     |                              | C ABI (amlyric.h)
                     v                              v
             +-------+-------+              +-------+-------+
             |  amlyric-core |<-------------+  amlyric-ffi  |
             +---------------+   re-export  +---------------+
                     ^
         +-----------+-----------+
         |                       |
+--------+--------+     +--------+--------+
| amlyric-playback|     |  amlyric-audio  |
| Win 只读进程探测 |     | Win WASAPI 环回 |
+-----------------+     +-----------------+
```

## 1. 共享核心 (`crates/core`)

不依赖任何窗口、图形或操作系统 API，核心模块均遵循平面模块化结构：

- `geom`：轻量二维几何类型（`Point`、`Vec2`、`Rect`），供排版、渲染与 FFI 复用。
- `ttml`：Apple Music XML/TTML 歌词解析（逐字与逐行时间轴、声部 `agents`、简繁中文与首选翻译提取、伴唱括号规范化）。
- `clock`：单调防抖播放时钟，平滑处理系统轮询周期性重复快照、双向 Seek 与暂停状态，绝不依赖音频包络推算进度。
- `cover` 与 `tones`：从 64×64 封面中提取聚类主色（**OKLab** 感知均匀空间分析），并用 precomputed `8×8` **CIELAB ΔE00** 距离矩阵为同时发声的多声部（合唱/对唱）分配高对比度柔化色调与网格采样倍率。
- `spectrum`：单声道 4096 点 Hann 窗 FFT（1024 帧步长），提取低/中/高频（`35–250`、`250–2000`、`2000–16000 Hz`）平滑能量与高通全频谱 `flux`、低频鼓点瞬态 `kick`，打包为 5 浮点结构 `Audio([low, mid, high, flux, kick])`。
- `aurora`：**Apple Music iOS 风格鼓点流体**：
  - 将 128×128 封面经暗部主题色提升与 O(N) 可分离三遍 Box Blur（`radius = 11`）形成无黑斑、保留丰富色云的柔和底图；切歌时保留上一张模糊贴图并在 `0.85s` 内做 `smoothstep` 交叉融合。
  - 利用基于移动均值基线的低频权重检测与双级阻尼包络（约 70ms 顺滑起音 / 420ms 缓慢回落）驱动单一方向柔和旋转（消除互扯乱流），并推动全局 `flow` 严格单调向前涌动。
  - 提供两套等价消费路径：`aurora.uniforms()` 供 GPU 着色器直接计算，以及 `aurora.render_field(columns, rows)` 在 CPU 侧与 GPU 逐像素同构生成低分辨率背景纹理（供 macOS CoreGraphics 绘制）。
- `layout`：使用显式 `VoiceId` 索引的多声部卡片入场、退场、双行避让、动画状态查询（`Plan::is_animating()`）与高亮字节区间计算，彻底脱离全局可变 UI 状态。

## 2. 锁定 C ABI (`crates/ffi`)

- `cbindgen.toml`（配合 `usize_is_size_t = true`）将 `crates/ffi/src/lib.rs` 的导出函数和结构体生成 `crates/ffi/include/amlyric.h`。
- 关键背景与音频接口：
  - `amlyric_background_{new,free,set_cover,advance,render,params}` 与 `AmlyricAuroraParams`
  - `amlyric_spectrum_{new_rate,free,clear,push,rms,visual,frame}`（5 浮点：`[low, mid, high, flux, kick]`）
- 单元测试 `header_matches_cbindgen` 在每次 `cargo test` 中校验提交的头文件与源码 ABI 零漂移。

## 3. Windows 前端 (`src/`)

- **事件驱动主机 (`src/app.rs` & `src/app/state.rs`)**：
  - `playback::spawn_notifying` 在快照实际变更时经由 `EventLoopProxy` 唤醒窗口重绘；歌词高亮、动画或纹理淡入退出均收敛至 `AppState::is_animating()` / `playing` 判断。
  - 空闲静止或暂停稳定后主循环切换至 `winit::event_loop::ControlFlow::Wait` 零唤醒休眠。
  - 支持 `Ctrl + 滚轮` 悬停无极缩放（`0.75× ~ 1.60×`，`Ctrl + 中键`复位）；上下边缘取消硬性禁区，由 `Plan::set_vertical_bounds` 自动防裁切；拖至屏幕左右 `10pt` 内自动收纳专辑封面至屏外，仅沿屏幕边缘保留封面背光，悬停边缘光带自动探出封面。
- **窗口与点击穿透 (`src/app/window.rs`)**：
  - 全工作区透明工具窗（`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`），无系统阴影视差；禁用 `winit` Raw Input（`DeviceEvents::Never`）。检测到前台全屏/无边框游戏时默认保持置顶可见并锁定纯点击穿透（禁用 `Ctrl` 解锁与贴边悬停探出），也支持通过配置项 `hide_in_fullscreen: true` 自动隐藏。
  - 默认启用系统级 `WS_EX_TRANSPARENT` 纯鼠标穿透（彻底移除 GDI `SetWindowRgn`）；仅在非全屏前台状态下，当光标位于歌词/封面或贴边光带热区且按住 `Ctrl` 时临时解除穿透，放行左键拖拽与滚轮缩放。
- **双 Pass DX12 (`DxgiFromVisual`) `wgpu` 管线 (`src/app/render/`)**：
  - **Pass 1 (`bubble.rs` / `bubble.wgsl`)**：单次实例绘制静止清晰的封面方块（居中底层 2D 高斯封面背光 + 极简 1px 静态描边）与圆角歌词卡片（单一方向柔和旋转底图 + 从封面侧向外扩散的节拍微光波浪 + 声部 tint 叠加 + 1px 顶部高光内描边 + 抗色带三角抖动），输出预乘 Alpha（`PreMultiplied`）。
  - **Pass 2 (`text.rs` / `text.wgsl`)**：基于缓存的 `cosmic-text` `Buffer` 完成 IBM Plex Sans / SC / TC 及系统后备字体的自动脚本分流排版，将栅格化字形装入 `1024×1024` 货架图集（图集满页重置时自动重新收集当前帧保证坐标有效），由着色器沿逐行计算的高亮边界执行 `10pt` 羽化 `smoothstep` 卡拉 OK 擦拭。
- **异步封面加载 (`src/artwork.rs` & `src/artwork/cache.rs`)**：工作线程只读取本地 Apple Music 缓存或原生句柄并解码 `64×64` `Cover` 与 `128×128` 模糊前/后源图，防止磁盘/图片解码阻塞渲染线程。

## 4. 只读原生探测 (`crates/playback` & `crates/audio`)

- Windows 进程探测隔离在独立子进程 `amlyric --native-worker` 中只读解析原生状态；`reader.rs` 与 `worker.rs` 显式区分瞬时切换（`Transition`）与失活/重启（`FactoryLost`），经短暂宽限窗保证切歌时画面平滑不闪烁。
- `crates/audio` 对目标 Apple Music 进程树做只读 WASAPI Process Loopback 音频分析，从不写入或缓存任何音频帧。
