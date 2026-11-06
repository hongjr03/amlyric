# amlyric

Apple Music for Windows 的桌面歌词悬浮窗。正式运行链路全部使用 Rust，不需要 Python；通过进程外只读方式获取官方客户端现有的歌曲身份、状态、缓存位置和 TTML。

## 构建与运行

需要 Windows x64、支持 DX12 的显卡、Rust 和 Windows 自带的 curl。网页登录使用系统 WebView2 Runtime。

```powershell
cargo build --locked
cargo run                         # 悬浮窗
cargo run -- status --seconds 8    # 原生身份、位置和歌词结构
cargo run -- login                # 可选：登录以补充歌词/目录封面，默认 cn
cargo run -- login --sf us
cargo run -- probe 1736268194      # 显式歌曲 ID 的歌词接口诊断
cargo run -- logout
```

构建后可直接运行 `target/debug/amlyric.exe`，或使用 `cargo build --release --locked` 构建发布版本。字体与读取 worker 均包含在同一个 exe 内。`AMLYRIC_DISABLE_NATIVE` 可禁止原生读取；旧 `AMLYRIC_PYTHON` 设置已移除。

原生歌词可以在不运行 `amlyric login` 的情况下直接显示：前提是 Apple Music 客户端自己已登录并提供当前项 TTML。额外登录用于现有目录接口补充，不是基础歌词显示的前置步骤。当前正式封面路径仍依赖有效 storefront；免额外登录的客户端封面读取已取得只读实测证据，尚未接入，见[资源研究进展](docs/research/no-login-resources.md)。

## 歌曲与歌词

- 只读布局目前支持 Apple Music **1.1792.39682.0 x64**。在打开目标进程前核对包名和 `AMP.Services.dll` SHA-256，未知版本明确报告不可用。
- 读取 worker 由同一个 exe 的内部模式运行，只申请查询与读取权限。分批寻找唯一有效工厂，再沿 `Current → NowPlayingItem → ContentDescriptor` 取得 AdamId，复制后复核身份、类型、状态和歌词句柄。无注入、远程调用或目标内存写入。
- 原生当前项是身份来源；SMTC、目录搜索、缓存顺序、ISRC 和邻近时间都不会替代它。`probe` 没有指定 ID 时也只读取原生 ID。独立 SMTC 诊断保留在 `examples/playback_health.rs`，不进入正式链路。
- 原生 TTML 无需登录。行级原生歌词可通过登录会话补充 `/syllable-lyrics`，缺少逐字资源时请求普通歌词。只选择完整资产，Line 不覆盖 Word，不拼接时间轴，也不生成虚假逐字时间。
- TTML 保留混合文本、词间空格、翻译、agents、重叠主唱和独立伴唱。缓存位于 `%LOCALAPPDATA%/amlyric/lyrics/v3/<storefront>/<songId>.json`，校验版本、身份和时间范围。同曲失败退避重试；切歌、源消失、会话更新使旧请求失效。
- 会话用 Windows DPAPI 加密存储在 `session.bin`，HTTP 凭据通过 stdin 传给 curl，不进入命令行或诊断输出。

时间仍来自**客户端缓存位置和本地单调时钟插值**，暂停和 seek 重锚定，连续 3 秒没有进度更新时停止外推。外部快照不是播放器内部原子事务；尚未接入引擎时钟，不承诺毫秒级可听同步精度。

## 悬浮窗

以封面为锚点，当前原文、翻译和伴唱分别显示为气泡。主唱固定 **29 号字**、伴唱 18、翻译 14；完整长句自然换行。顶部以封面顶边为基准，原文顶边对齐，翻译位于上方，换行与后续气泡向下展开。底部以封面底边为基准，原文底边对齐，翻译位于下方，向上展开。封面固定为 **64 × 64 px**，与单行主唱气泡等高，原文换行不会改变封面尺寸。

所有气泡和封面使用 14 px 圆角，气泡统一横向内边距 14 px、纵向 8 px，封面到气泡也间隔 14 px。原文与翻译、同组主唱与伴唱间隔 4 px，不同主唱组间隔 10 px。位于屏幕左侧时整组左对齐，右侧整组右对齐；上方向下生长、下方向上生长。拖动封面或任一气泡移动整组，松开后重新确定方向。配置保存封面锚点和气泡宽度，旧窗口位置会迁移，不再使用旧的固定宽高。

同时演唱的声部独立进出，伴唱可以晚于主唱结束。唱完先以完整透明度停留 240 ms，再用 180 ms 淡出；淡出后释放占位，其余气泡平滑收拢。新句仍按真实开始时间进入，跳转不会补播已结束的句子。暂停冻结歌词时钟和背景，进出/让位动画允许收敛；跳转直接重建当前声部。Windows 关闭客户端动画时保留短暂停留并直接移除。窗口通过 WGPU DX12 的 DirectComposition 表面进行逐像素透明合成。

透明承载窗口覆盖当前显示器工作区，只有封面和可见气泡的圆角联合区域接收鼠标，空白穿透到下方应用。整组拖动使用非激活的原生鼠标捕获，不抢前台焦点，不再提供旧矩形窗口的边缘缩放。见[气泡实现验证](docs/validation/bubbles.md)及[交互原型](docs/design/bubbles/README.md)。

封面按原生 ID/storefront 获取，四区颜色驱动实心圆角网格背景，Windows 原生圆角裁剪露出桌面。音频来自核实路径的 Apple Music / AMPLibraryAgent 进程树回环，只在内存分析，绝不使用整台设备回环。48 kHz 双声道独立做 4096 点 Hann FFT、1024 步进，低中高三段控制不同运动；暂停冻结。回环要求 Windows build 20348+，不可用时依次使用应用音量表、歌词活动。界面只接收能量值，音频不保存、不上传。见[频谱验证](docs/validation/spectrum.md)。

没有歌名、歌手、专辑名、下一句预览、菜单、点击操作、滚轮、全局快捷键、锁定状态或手动延迟调整。窗口不主动获取焦点。配置忽略旧偏移/锁定/固定宽高等字段。退出可关闭启动终端或结束 `amlyric`。

字体内嵌 IBM Plex Sans / SC / TC，SIL OFL 1.1，见 `assets/fonts/LICENSE-IBMPlex.txt`。

## 项目与验证

源码按 `playback`、`lyrics`、`apple`、`overlay`、`audio` 组织。模块职责和数据流见[架构说明](docs/architecture.md)，检查命令与桌面测试见[开发说明](CONTRIBUTING.md)。

```powershell
cargo fmt --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

当前自动检查为 66 项单元测试和 3 项进程集成测试，另有 4 项需要桌面、网络或实时音频的测试默认忽略。旧 Python 读取器及其测试已删除；`tests/desktop/` 中的 Python 脚本仅用于可选的真实鼠标/像素验证，不是运行依赖。

当前证据见[验证索引](docs/validation/README.md)，历史调研见[文档索引](docs/README.md)。历史 Frida 实验曾崩溃，具体触发点仍未查明；生产代码已移除该路径。短时检查不等于长期稳定性或可听同步验收。
