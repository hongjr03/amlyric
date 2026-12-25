# amlyric for macOS

原生 macOS（Apple Silicon / macOS 14.2+）只读桌面悬浮歌词工具。界面由 Swift / AppKit 承载，核心解析、设计规范、排版、时钟、音频分析与鼓点响应式流体背景（Aurora）由同一份 Rust 核心 `crates/ffi` 提供。

> 说明：Windows 与 Web 端请看根目录 [README.md](../README.md)；架构与设计规范见 [docs/architecture.md](../docs/architecture.md) 与 [docs/design-system.md](../docs/design-system.md)。

## 环境要求与构建

需要 Rust toolchain 与 Swift / Xcode CommandLineTools（`swift build` 无完整 Xcode 也能构建并执行 `selftest`）。

```bash
./macos/Scripts/build-ffi.sh             # 编译 target/release/libamlyric_ffi.a 并复制到 macos/.build/ffi/
swift build --package-path macos         # 构建 Swift App 与 CLI
```

常用运行与内置诊断：

```bash
swift run --package-path macos amlyric               # 启动桌面悬浮歌词（可拖拽气泡位置）
swift run --package-path macos amlyric selftest      # 运行全套自检（缓存 / 频谱 / Aurora 场 / CoreText / FFI）
swift run --package-path macos amlyric demo          # 离线预览气泡样式与流体动画
swift run --package-path macos amlyric status        # 只读查看当前 Apple Music 身份与歌词结构
swift run --package-path macos amlyric audio         # 只读观测「音乐」进程 3 频段、flux 与 kick 包络
swift run --package-path macos amlyric render /tmp/out.png   # 离屏渲染对比一张真实气泡与 Aurora 背景 PNG
```

打包 `.app`：

```bash
./macos/Scripts/make-app.sh
```

## 背景、视觉与可扩展机制

1. **同一套鼓点流体核心**：每张封面截取 `128×128` RGBA 交给 `amlyric_background_set_cover` 完成暗部提亮与三遍模糊，随后由 `MusicAudioTap` 实时提取的 `[low, mid, high, flux, kick]` 驱动单向柔和旋转、跨帧交叉淡入与鼓点泛光，与 Windows 端共用统一物理方程。
2. **统一比例圆角与同心描边**：`Layout`（`CoreTypes.swift`）镜像 `crates/core/src/design.rs`，封面、主歌词、伴唱、翻译与元信息气泡均使用各自的比例圆角与 1px 同心顶部高光内描边。
3. **居中 2D 高斯背光、贴边收纳与悬停元信息**：封面背面渲染对称扩散的 2D 高斯背光；拖至屏幕左右 `10pt` 内自动收纳至屏外并保留边缘光带，鼠标靠近自动探出；悬停封面时在其外侧浮出歌名 / 歌手 / 专辑气泡（停靠状态下自动推让翻译气泡）。
4. **无极缩放与上下自由拖拽**：支持 `Cmd / Ctrl + 滚轮` 悬停无极缩放（`0.75× ~ 1.60×`，中键复位）；靠近顶/底边缘时翻译与主歌词自动防裁切避让。
5. **可扩展边界**：`LyricProvider` 协议（`ClientCache` 已遵循）支持在 `PlaybackController` 中按优先级注入多个歌词源；`MusicAudioTap` 支持通过 `bundleIdentifiers` 指定目标播放器。详见 [docs/extending.md](../docs/extending.md)。
6. **静止零额外开销**：当播放暂停、脉冲与探出动画归零后，`background.advance` 返回 `false`，主控不再重新栅格化或重绘背景图像。
