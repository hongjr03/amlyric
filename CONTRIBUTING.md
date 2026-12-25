# 协作与开发指南

欢迎对 `amlyric` 提交改进！为保证项目精简、跨端一致且安全可控，请遵循以下规范。

## Workspace 目录约定

- 核心逻辑放在 `crates/`（Windows 前端在 `src/`，macOS Swift 工程在 `macos/`，Web 工作室在 `web/`）。
- Rust 模块请使用 **文件名 + 同名子目录**（例如 `src/app.rs` 与 `src/app/`），禁止引入 `mod.rs`。
- `crates/core`、`crates/ffi` 与 `crates/wasm` 必须保持零窗口系统、零平台 GUI 库和零进程/文件系统副作用依赖。
- 圆角、间距与字号基准统一在 `crates/core/src/design.rs` 维护，跨端改动须同步更新 FFI、Swift（`Layout`）与 Web（`web/src/render/design.ts`）镜像。详见 [docs/design-system.md](docs/design-system.md)。

## 跨端 FFI 约束

修改 `crates/ffi/src/lib.rs` 中导出的任何结构体或函数签名后，必须同步重新生成 C 头文件并保持 `usize_is_size_t = true`（确保 macOS Swift 映射为 `Int`）：

```powershell
$env:AMLYRIC_UPDATE_HEADER="1"
cargo test -p amlyric-ffi
Remove-Item Env:AMLYRIC_UPDATE_HEADER
```

并同步检查 `crates/ffi/smoke.swift` 与 `macos/Sources/` 中的 Swift 调用方与 `AmlyricChecks`。

## 测试原则

- 只编写高信号、低冗余的精准单测/回归测试（核心算法、状态机转换、真实边界缺陷回归），避免堆砌冗长低价值夹具或跨端重复覆盖的样式验证。
- 所有只读集成探索（如 Apple Music 本机状态观测）保持 `#[ignore]`。

## 提交前验证

在 Windows 上确认以下检查通过：

```powershell
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy -p amlyric-core -p amlyric-ffi -p amlyric-playback -p amlyric-audio -p amlyric-wasm --all-targets -- -D warnings
cargo build --release
npx --prefix web tsc -p web/tsconfig.json --noEmit
npm --prefix web run build
```

在 macOS 上同时执行 `./macos/Scripts/build-ffi.sh` 与 `swift test --package-path macos`（或 `amlyric selftest`）。

## 只读安全红线

- 不对 Apple Music 或其他桌面播放器注入代码、写入内存或发送模拟键鼠/UI 自动化指令。
- 桌面端不携带账号、Cookie、Developer Token 或任何在线歌词搜索接口。
- 歌词时间进度严格以播放器只读时间轴为真源，不依据音频频谱伪造或推动歌词时间戳。
