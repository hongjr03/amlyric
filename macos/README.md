# amlyric for macOS

原生 macOS（Apple Silicon / macOS 14.2+）只读桌面悬浮歌词工具。界面由 Swift / AppKit 承载，核心解析、排版、时钟、音频分析与 **Apple Music iOS 风格鼓点响应式流体背景（Aurora）** 由同一份 Rust 核心 `crates/ffi` 提供。

> 说明：Windows 端请看根目录 [README.md](../README.md)；设计细节见 [DESIGN.md](DESIGN.md)。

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

## 背景与视觉机制

1. **同一套鼓点流体核心**：每张封面截取 `128×128` RGBA 交给 `amlyric_background_set_cover` 完成三遍模糊，随后由 `MusicAudioTap` 实时提取的 `[low, mid, high, flux, kick]` 驱动双涡旋旋转、三层镜像叠加与鼓点泛光，与 Windows GPU 版本共用统一物理方程。
2. **静止零额外开销**：当播放暂停且脉冲/淡入动画归零后，`background.advance` 返回 `false`，主控不再重新栅格化或重绘背景图像。
3. **1px 顶部玻璃高光边**：每个独立 `BubbleWindow` 内侧绘制与圆角同心的顶部渐弱高光边，提升悬浮胶囊与浅色桌面壁纸间的层次分离度。
