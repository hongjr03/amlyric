# amlyric

跨平台只读悬浮歌词工具与歌词卡片工作室，目前支持 **Windows x64**、**macOS 14.2+** 与 **Web**。三端共用同一份平台无关的 Rust 核心引擎（`crates/core`），呈现鼓点响应的单向流体模糊封面背景（Aurora）、逐字羽化卡拉 OK 擦拭以及比例统一的磨砂玻璃胶囊卡片。

## 核心特性

### 视觉与交互

- **鼓点响应式流体背景（Aurora）**：将 128×128 封面经暗部提亮与三遍可分离 Box Blur 生成柔和底图；由只读进程级音频分析提取 `[low, mid, high, flux, kick]` 驱动单一方向柔和旋转、封面侧节拍微光波浪与 0.85s 跨帧交叉淡入淡出。
- **居中 2D 高斯封面背光**：专辑封面保持静止清晰，底层渲染对称扩散的 2D 高斯环境背光与 1px 顶部高光内描边。
- **统一比例圆角规范**：所有气泡、封面与嵌套容器的圆角统一由 `crates/core/src/design.rs` 推导（气泡按短边 `22%` 约束在 `[6, 16]pt`，封面按次线性曲线从 `14pt` 缩放至 `28pt`，内描边遵循同心嵌套）。详见 [docs/design-system.md](docs/design-system.md)。
- **克制且顺手的桌面交互**：
  - Windows 默认开启系统级 `WS_EX_TRANSPARENT` 纯鼠标穿透，非全屏状态下悬停热区并按住 `Ctrl` 临时解锁拖拽/缩放，前台全屏应用自动锁定穿透（可选 `hide_in_fullscreen: true` 自动隐藏）。
  - 支持 `Ctrl / Cmd + 滚轮` 悬停无极缩放（`0.75× ~ 1.60×`，中键复位）。
  - 拖至屏幕左右 `10pt` 内自动收纳封面至屏外并沿边缘保留封面背光，鼠标靠近光带自动探出；悬停封面时在其外侧浮出歌名 / 歌手 / 专辑气泡。

### 多平台原生前端

- **Windows**：`winit` + 原生 **D3D11 + DirectComposition** + `cosmic-text` 懒加载字体双 Pass 管线（无 `wgpu` / DX12 / `egui` 依赖），按场景动态收缩交换链并采用事件驱动低唤醒循环。
- **macOS**：Swift / AppKit 无边框置顶浮窗（CoreGraphics + CoreText + CoreAudio Process Tap），经由 `cbindgen` 锁定的 C ABI（`crates/ffi/include/amlyric.h`）驱动同一份 Rust 核心。
- **Web 工作室**：基于 React + Vite 与 `amlyric-wasm` 的纯前端 5 幕交互歌词卡片生成器，支持四象限拖拽排版与 PNG / SVG 导出。

### 歌词与可扩展架构

- **TTML + LRC 双格式解析**：
  - TTML 支持逐字/逐行时间轴、多声部 OKLab / CIELAB ΔE00 配色、伴唱括号规范化、Ruby 读音过滤，以及 `<translation type="replacement">` 简繁替换（优先保留替换节点自带逐字时间轴，其次按字符位置重映射原 `syllables`，无法对齐时安全退化为逐行高亮，绝不叠成副行字幕）。
  - LRC 支持标准逐行、同时间戳双语行合并与增强 `<mm:ss.xx>` 逐字时间轴。
- **解耦扩展点**：通过 `PlayerProvider`、`LyricsProvider`、`ArtworkProvider` 与 `ProcessMatcher` 抽象隔离 Apple Music 适配层，方便后续接入其他播放器、歌词源与封面源（详见 [docs/extending.md](docs/extending.md)）。
- **只读原则**（桌面端）：不对播放器注入代码、不模拟按键或鼠标点击、不读取或携带任何账号凭据，也不发起任何网络请求。

## 仓库结构

| 路径 | 职责 |
| :--- | :--- |
| `crates/core` | 纯平台无关核心：设计规范 `design`、TTML/LRC 解析、`clock`、OKLab/ΔE00 `tones`、4096 点 FFT `spectrum`、`aurora` 流体背景、`layout` 排版状态机 |
| `crates/ffi` | 对 macOS Swift 暴露的 C ABI（由 `cbindgen` 锁定 `crates/ffi/include/amlyric.h`，详见 [crates/ffi/README.md](crates/ffi/README.md)） |
| `crates/wasm` | 对 Web 前端暴露的 WebAssembly 绑定（`aurora`、调色板、TTML 解析与多声部配色） |
| `crates/playback` | 播放器与歌词源抽象（`PlayerProvider` / `LyricsProvider` / `ArtworkRef` / `Resolver`）及 Windows Apple Music 只读适配器（隔离 `--native-worker`） |
| `crates/audio` | `ProcessMatcher` 进程筛选抽象与 Windows WASAPI 进程树环回音频分析 |
| `src/` | Windows 桌面前端（`winit` + D3D11/DirectComposition + `cosmic-text`、`ArtworkProvider`、`config`、`cli`） |
| `macos/` | macOS Swift / AppKit 原生工程（详见 [macos/README.md](macos/README.md)） |
| `web/` | Web 歌词卡片工作室（React + Vite + `amlyric-wasm`） |
| `assets/fonts/` | 内嵌 IBM Plex Sans / SC / TC 字体（懒加载） |
| `docs/` | 架构、设计规范与扩展开发文档 |

## 构建与运行

### Windows

需要 Rust toolchain 与 Windows SDK（`x86_64-pc-windows-msvc`）。

```powershell
cargo build --release
.\target\release\amlyric.exe
```

常用诊断子命令：

- `amlyric status [--seconds 8]`：只读输出当前播放器、歌曲身份、时间轴与歌词来源统计
- `amlyric doctor`：从本地 Apple Music 客户端二进制派生内部布局探测报告

### macOS

需要 Rust toolchain 与 Swift / Xcode CommandLineTools（macOS 14.2+），完整说明见 [macos/README.md](macos/README.md)。

```bash
./macos/Scripts/build-ffi.sh
swift build --package-path macos
swift run --package-path macos amlyric
```

### Web 工作室

需要 Node.js 与 npm。

```bash
npm --prefix web install
npm --prefix web run dev     # 本地开发预览
npm --prefix web run build   # 生产构建至 web/dist/
```

## 检查与测试

```powershell
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy -p amlyric-core -p amlyric-ffi -p amlyric-playback -p amlyric-audio -p amlyric-wasm --all-targets -- -D warnings
npx --prefix web tsc -p web/tsconfig.json --noEmit
npm --prefix web run build
```

## 文档导航

- [架构设计](docs/architecture.md)
- [设计规范（圆角、空间与排版）](docs/design-system.md)
- [扩展指南（接入新播放器 / 歌词源 / 封面源）](docs/extending.md)
- [协作与开发规范](CONTRIBUTING.md)
- [macOS 端说明](macos/README.md)
- [C ABI 说明](crates/ffi/README.md)
