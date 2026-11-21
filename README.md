# amlyric

为 Apple Music 桌面端设计的只读悬浮歌词工具，支持 **Windows x64** 与 **macOS**：呈现 Apple Music iOS 风格的鼓点响应式流体模糊封面背景、逐字羽化卡拉 OK 擦拭、以及简洁的半透明磨砂玻璃胶囊卡片。

## 核心特性

- **鼓点响应式流体背景（Aurora）**：将 128×128 封面经三遍 box blur 生成柔和底图，通过自动增益（AGC）低频鼓点脉冲推动双涡旋旋转、三层反向旋转镜像采样、线性自然饱和度与平滑高光压缩，在切歌时做 0.85s 跨帧交叉淡入淡出。
- **纯净原生渲染**：
  - **Windows**：直接采用 `winit` + `wgpu`（DX12 `DxgiFromVisual`）+ `cosmic-text` 双 Pass GPU 管线，不再依赖 `egui` / `eframe`。包含 SDF 圆角抗锯齿与 1px 顶部高光玻璃内描边、动态字形图集与平滑 `smoothstep` 卡拉 OK 擦拭，以及零轮询事件驱动休眠。
  - **macOS**：Swift / AppKit 无边框置顶浮窗（`NSApplication` + CoreText + CoreAudio Process Tap），经由 `cbindgen` 锁定的 C ABI 与同一份 Rust 核心逐帧对齐。
- **只读原则**：不注入 Apple Music、不模拟按键或鼠标点击、不携带或读取任何账号凭据，也不发起任何网络请求。

## 仓库结构

| 路径 | 职责 |
| :--- | :--- |
| `crates/core` | 纯平台无关核心：TTML 解析、时间轴（Clock）、封面色彩（OKLab / CIELAB ΔE00 音色分配）、4096 点 FFT 频谱与鼓点包络、Aurora 流体背景、歌词排版状态机 |
| `crates/ffi` | 对 macOS Swift 暴露的 C ABI（由 `cbindgen` 锁定 `crates/ffi/include/amlyric.h`） |
| `crates/playback` | Windows Apple Music 只读进程监测（隔离 `--native-worker`）与本地缓存解析 |
| `crates/audio` | Windows 进程树 WASAPI 环回音频采集 |
| `src/` | Windows 桌面前端（`winit` + `wgpu` + `cosmic-text`、`config`、`artwork`、`cli`） |
| `macos/` | macOS 原生 Swift 移植工程（详情见 [macos/README.md](macos/README.md)） |
| `assets/fonts/` | 内嵌 IBM Plex Sans / SC / TC 字体，确保跨机清晰一致的混排效果 |

## Windows 构建与运行

需要 Rust toolchain 与 Windows SDK（MSVC 目标 `x86_64-pc-windows-msvc`）。

```powershell
cargo build --release
.\target\release\amlyric.exe
```

常用诊断子命令：

- `amlyric status [--seconds 8]`：只读查看原生播放身份、时间轴与解析后的歌词统计
- `amlyric doctor`：从本地 Apple Music 客户端二进制派生内部布局探测报告

## 检查与测试

```powershell
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

更多模块设计见 [docs/architecture.md](docs/architecture.md)，协作与编码规范见 [CONTRIBUTING.md](CONTRIBUTING.md)。
