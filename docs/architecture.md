# 架构设计

`amlyric` 将平台无关的核心引擎收敛在 Rust workspace 的 `crates/` 中，分别驱动 Windows 原生 D3D11 + DirectComposition 前端、macOS Swift / AppKit 原生渲染前端以及 Web 分享卡片工作室。

## Workspace 分层

```text
+--------------------+    +--------------------+    +--------------------+
| Windows src/app/   |    | macos/ Swift AppKit|    | web/ React + Vite  |
| winit+D3D11+DComp  |    | CoreGraphics/Text  |    | 5-Act Card Studio  |
+---------+----------+    +---------+----------+    +---------+----------+
          |                         | C ABI (amlyric.h)       | wasm-bindgen
          |                         v                         v
          |               +---------+----------+    +---------+----------+
          |               |    amlyric-ffi     |    |    amlyric-wasm    |
          |               +---------+----------+    +---------+----------+
          |                         |                         |
          +-------------------------+-------------------------+
                                    v
                          +---------+----------+
                          |    amlyric-core    |
                          +--------------------+
                                    ^
                    +---------------+---------------+
                    |                               |
          +---------+----------+          +---------+----------+
          |  amlyric-playback  |          |   amlyric-audio    |
          |  Player / Lyrics   |          |   ProcessMatcher   |
          |  Provider 抽象层    |          |   + WASAPI 环回    |
          +--------------------+          +--------------------+
```

## 1. 共享核心 (`crates/core`)

不依赖任何窗口、图形或操作系统 API，核心模块均遵循平面模块化结构：

- `design`：跨端统一设计规范（空间、排版与比例圆角函数 `surface_radius` / `artwork_radius` / `concentric_radius` / `inner_stroke_radius`）。详情见 [docs/design-system.md](design-system.md)。
- `geom`：轻量二维几何类型（`Point`、`Vec2`、`Rect`），供排版、渲染与 FFI 复用。
- `ttml` 与 `lrc`：多格式歌词解析（`LyricsFormat::{Ttml, Lrc}` 与 `parse_format`），统一产出 `Lyrics` 模型（逐字/逐行时间轴、声部 `agents`、翻译、伴唱）：
  - `ttml` 将 `<translation type="replacement">` 与副行字幕 `type="subtitle"` 分离处理，替换时优先使用替换节点自带逐字时间轴，其次按字符位置重映射原 `syllables`（伴唱自动尝试剥离外层括号对齐），无法对齐时安全退化为逐行高亮。
  - `lrc` 支持标准逐行时间戳、同时间戳双语行合并与增强 `<mm:ss.xx>` 逐字时间轴。
- `clock`：单调防抖播放时钟，平滑处理系统轮询周期性重复快照、双向 Seek 与暂停状态，绝不依赖音频包络推算进度。
- `cover` 与 `tones`：从 64×64 封面中提取聚类主色（**OKLab** 感知均匀空间分析），并用 precomputed `8×8` **CIELAB ΔE00** 距离矩阵为同时发声的多声部（合唱/对唱）分配高对比度柔化色调与网格采样倍率。
- `spectrum`：单声道 4096 点 Hann 窗 FFT（1024 帧步长），提取低/中/高频平滑能量与高通全频谱 `flux`、低频鼓点瞬态 `kick`，打包为 5 浮点结构 `Audio([low, mid, high, flux, kick])`。
- `aurora`：鼓点流体模糊背景引擎，提供 GPU Uniform 与 CPU 逐像素同构渲染两条消费路径。
- `layout`：使用显式 `VoiceId` 索引的多声部卡片入场、退场、双行避让、动画状态查询与高亮区间计算；为每个 `Surface` 计算并携带 `radius`。

## 2. 解耦扩展点（多播放器 / 多歌词源 / 多封面源）

- **播放源与歌词源 (`crates/playback`)**：
  - `PlayerProvider`：抽象播放器身份、时间轴与内嵌歌词/封面快照（`AppleMusicPlayerProvider` 封装隔离 `--native-worker`）。
  - `LyricsProvider`：抽象外部歌词解析器，按优先级链式调用（`AppleMusicCacheLyricsProvider` 仅读取 Apple Music 本地缓存）。
  - `Resolver` 与 `Coordinator` 完全不依赖特定播放器命名或格式，内嵌歌词优先于外部提供方。
  - `ArtworkRef`：通用封面引用枚举（`AppleMusicNative` / `FilePath` / `InlineBytes`）。
  - `LyricSource`：`Native` / `ClientCache` / `LocalFile` / `Custom(String)`。
- **音频匹配 (`crates/audio`)**：
  - `ProcessMatcher` 抽象目标进程与音频会话筛选（默认 `AppleMusicMatcher`，可用 `AnyMatcher` 组合多播放器）。
- **封面加载 (`src/artwork.rs`)**：
  - `ArtworkProvider` 抽象封面字节获取，`DefaultArtworkProvider` 支持 `InlineBytes`、`FilePath` 与 Apple Music 本地缓存（均受 4 MiB 上限约束）。
- **macOS 镜像抽象 (`macos/Sources/AmlyricCore/`)**：
  - `LyricProvider` 协议（`ClientCache` 已遵循）支持在 `PlaybackController` 中注入多个歌词源；`MusicAudioTap` 支持传入 `bundleIdentifiers` 列表。

接入自定义实现的具体步骤见 [docs/extending.md](extending.md)。

## 3. 锁定 C ABI (`crates/ffi`)

- `cbindgen.toml`（配合 `usize_is_size_t = true`）将 `crates/ffi/src/lib.rs` 导出生成 `crates/ffi/include/amlyric.h`。
- 关键接口包括：
  - 排版与设计：`AmlyricScene.cover_radius`、`AmlyricSurface.radius`、`amlyric_design_surface_radius`、`amlyric_design_artwork_radius`
  - 多格式歌词：`amlyric_lyrics_parse_format`（`AMLYRIC_FORMAT_TTML` / `AMLYRIC_FORMAT_LRC`）
  - 背景与音频：`amlyric_background_*`（含 `render_cover_glow`）与 `amlyric_spectrum_*`
- 单元测试 `header_matches_cbindgen` 在每次 `cargo test` 中校验头文件零漂移。

## 4. WebAssembly 与 Web 工作室 (`crates/wasm` & `web/`)

- `crates/wasm` 将 `amlyric-core` 的 Aurora 背景渲染、居中 2D 高斯背光、OKLab 调色板提取、TTML 解析与多声部配色以 `wasm-bindgen` 导出给浏览器端。
- `web/` 基于 React + Vite 实现 5 幕交互歌词卡片工作室（展示轮播 → 3D 翻转搜索 → 专辑墙 → 锁定封面与滚轮选词 → 四象限拖拽排版与 PNG/SVG 导出），并由 `web/src/render/design.ts` 镜像 `crates/core/src/design.rs` 的比例圆角与空间规范。

## 5. Windows 前端 (`src/`)

- **事件驱动主机 (`src/app.rs` & `src/app/state.rs`)**：
  - 组合根显式注入 `playback::default_players()`、`playback::default_lyrics_providers()` 与 `Meter::with_matcher(Arc::new(AppleMusicMatcher))`。
  - 支持 `Ctrl + 滚轮` 悬停无极缩放（`0.75× ~ 1.60×`）、贴边收纳封面与悬停探出、封面外侧元信息气泡、全屏自动穿透锁定（或配置隐藏）。
- **窗口与点击穿透 (`src/app/window.rs`)**：
  - 全工作区透明工具窗，默认系统级 `WS_EX_TRANSPARENT` 纯穿透；仅在非全屏状态下悬停热区并按住 `Ctrl` 时临时解除穿透。
- **双 Pass D3D11 + DirectComposition 管线 (`src/app/render/`)**：
  - **Pass 1 (`bubble.rs` / `bubble.hlsl`)**：实例化绘制封面（`artwork_radius` + 2D 高斯背光）与圆角歌词气泡（逐 `Surface` 的比例 `radius` + 鼓点微光波浪 + 1px 顶部高光内描边）。
  - **Pass 2 (`text.rs` / `text.hlsl`)**：`cosmic-text` 懒加载字体排版与动态字形图集，着色器执行羽化 `smoothstep` 卡拉 OK 擦拭。
- **异步封面加载 (`src/artwork.rs` & `src/artwork/cache.rs`)**：基于 `ArtworkProvider` 在后台线程解码 `64×64` `Cover` 与 `128×128` 源图/模糊底图。
