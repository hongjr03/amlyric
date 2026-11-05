# amlyric

Apple Music for Windows 的桌面歌词悬浮窗。正式运行链路全部使用 Rust，不需要 Python；通过进程外只读方式获取官方客户端现有的歌曲身份、状态、缓存位置和 TTML。

## 构建与运行

需要 Windows x64、Rust 和 Windows 自带的 curl。网页登录使用系统 WebView2 Runtime。

```powershell
cargo build --locked
cargo run                         # 悬浮窗
cargo run -- status --seconds 8    # 原生身份、位置和歌词结构
cargo run -- login                # Apple 网页登录，默认 cn
cargo run -- login --sf us
cargo run -- probe 1736268194      # 显式歌曲 ID 的歌词接口诊断
cargo run -- logout
```

构建后可直接运行 `target/debug/amlyric.exe`，或使用 `cargo build --release --locked` 构建发布版本。字体与读取 worker 均包含在同一个 exe 内。`AMLYRIC_DISABLE_NATIVE` 可禁止原生读取；旧 `AMLYRIC_PYTHON` 设置已移除。

## 歌曲与歌词

- 只读布局目前支持 Apple Music **1.1792.39682.0 x64**。在打开目标进程前核对包名和 `AMP.Services.dll` SHA-256，未知版本明确报告不可用。
- 读取 worker 由同一个 exe 的内部模式运行，只申请查询与读取权限。分批寻找唯一有效工厂，再沿 `Current → NowPlayingItem → ContentDescriptor` 取得 AdamId，复制后复核身份、类型、状态和歌词句柄。无注入、远程调用或目标内存写入。
- 原生当前项是身份来源；SMTC、目录搜索、缓存顺序、ISRC 和邻近时间都不会替代它。`probe` 没有指定 ID 时也只读取原生 ID。独立 SMTC 诊断保留在 `examples/playback_health.rs`，不进入正式链路。
- 原生 TTML 无需登录。行级原生歌词可通过登录会话补充 `/syllable-lyrics`，缺少逐字资源时请求普通歌词。只选择完整资产，Line 不覆盖 Word，不拼接时间轴，也不生成虚假逐字时间。
- TTML 保留混合文本、词间空格、翻译、agents、重叠主唱和独立伴唱。缓存位于 `%LOCALAPPDATA%/amlyric/lyrics/v3/<storefront>/<songId>.json`，校验版本、身份和时间范围。同曲失败退避重试；切歌、源消失、会话更新使旧请求失效。
- 会话用 Windows DPAPI 加密存储在 `session.bin`，HTTP 凭据通过 stdin 传给 curl，不进入命令行或诊断输出。

时间仍来自**客户端缓存位置和本地单调时钟插值**，暂停和 seek 重锚定，连续 3 秒没有进度更新时停止外推。外部快照不是播放器内部原子事务；尚未接入引擎时钟，不承诺毫秒级可听同步精度。

## 悬浮窗

左侧封面，右侧当前歌词与已有翻译。默认 680 × 220 逻辑像素，内部拖动移动，边缘拖动缩放并保存。用户尺寸是固定边界，播放和切歌不改变宽高。

原文、翻译各占一行；短句按 agent 靠左或靠右，不水平居中。长句独立横向滚动：逐字原文跟随真实高亮进度，行级原文和翻译按整句时长滚动，句首句尾停留。每条重叠人声独立计时、显示和滚动。

只给当前人声分配空间。主唱固定 **29 号字**，伴唱更小、更淡。空间不足先压缩行距、间距、垂直留白，再缩小伴唱和翻译，不缩主唱。极多声部超过压紧后的物理高度时，人声组在窗口内纵向滚动，无法始终同时完整可见。详见[布局验证](docs/validation/fixed-layout.md)。

封面按原生 ID/storefront 获取，四区颜色驱动实心圆角网格背景，Windows 原生圆角裁剪露出桌面。音频来自核实路径的 Apple Music / AMPLibraryAgent 进程树回环，只在内存分析，绝不使用整台设备回环。48 kHz 双声道独立做 4096 点 Hann FFT、1024 步进，低中高三段控制不同运动；暂停冻结。回环要求 Windows build 20348+，不可用时依次使用应用音量表、歌词活动。界面只接收能量值，音频不保存、不上传。见[频谱验证](docs/validation/spectrum.md)。

没有歌名、歌手、专辑名、下一句预览、菜单、点击操作、滚轮、全局快捷键、锁定状态或手动延迟调整。窗口不主动获取焦点。配置只保存位置和宽高，旧偏移/锁定等字段被忽略。退出可关闭启动终端或结束 `amlyric`。

字体内嵌 IBM Plex Sans / SC / TC，SIL OFL 1.1，见 `assets/fonts/LICENSE-IBMPlex.txt`。

## 项目与验证

源码按 `playback`、`lyrics`、`apple`、`overlay`、`audio` 组织。模块职责和数据流见[架构说明](docs/architecture.md)，检查命令与桌面测试见[开发说明](CONTRIBUTING.md)。

```powershell
cargo fmt --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

当前自动检查为 62 项单元测试和 3 项进程集成测试，另有 4 项需要桌面、网络或实时音频的测试默认忽略。旧 Python 读取器及其测试已删除；`tests/desktop/` 中的 Python 脚本仅用于可选的真实鼠标/像素验证，不是运行依赖。

当前证据见[验证索引](docs/validation/README.md)，历史调研见[文档索引](docs/README.md)。历史 Frida 实验曾崩溃，具体触发点仍未查明；生产代码已移除该路径。短时检查不等于长期稳定性或可听同步验收。
