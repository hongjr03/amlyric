# amlyric

Apple Music for Windows 的桌面歌词悬浮窗。

默认通过进程外只读方式读取官方客户端现有的 Player 模型，取得原生歌曲 ID、队列项、播放状态、缓存位置和 TTML。应用不加载 Frida，也不需要实验开关；不使用 SMTC/search 自动替代原生身份。

手动延迟调整已删除，包括偏移配置、`Ctrl+Alt+[` / `Ctrl+Alt+]` 和提示。旧配置里的偏移字段不再生效。

## 读取与歌词链路

- 当前只读布局支持 Apple Music **`1.1792.39682.0 x64`**。先核对安装版本和 `AMP.Services.dll` SHA-256，再以查询与读取权限打开进程。未知版本报告源不可用，需要重新核对布局。
- 分批扫描已提交的可读写私有内存，只寻找已验证的 Player 工厂类型；完成扫描且只有一个有效工厂后，沿 `Current → NowPlayingItem → ContentDescriptor` 取得 AdamId。不会从旧队列对象、时间邻近或缓存顺序推断当前歌曲。
- 复制前后复核对象类型、Player、播放项、队列 ID、描述符、状态和歌词句柄；不一致样本不发布。这是有校验的外部快照，不是客户端内部的原子事务。
- 原生歌词只有行级时，使用登录会话请求 Apple `/syllable-lyrics`；逐字资源缺失时请求普通歌词。选择完整的一份时间轴，不拼接不同资产；行级结果不会覆盖 Word 结果。
- 缓存使用 `lyrics/v3/<storefront>/<songId>.json`，校验解析版本、地区、歌曲与文本时间范围，并保留人声 agent/role。临时网络失败在同曲内退避重试，保留可显示的歌词；切歌、播放源消失和会话重载使旧请求失效。旧 v2 缓存不再读取。
- TTML 保留混合文本、词间空格、嵌套 span、实体、翻译、演唱者 agent 和独立伴唱。重叠主唱同时显示，伴唱按自身时间进入与结束。逐字歌词按真实音节时间填充，间隙保持；行级歌词整行高亮。
- 时钟使用客户端缓存位置与本地单调时钟插值，允许暂停和 seek 重锚定；连续 3 秒没有进度更新时停止外推。**尚未接入引擎时间，不承诺毫秒级可听同步精度。**

先前的注入实验发生过 `frida-agent.dll` 崩溃，具体触发点尚未查明。当前应用已移除对该注入路径的调用；这不等于旧注入方案已修复。实现、证据和限制见[进程外读取说明](docs/research/native-external-reader.md)。

## 构建与诊断

需要 Windows x64、Rust、Python x64（仅标准库）和 Windows 自带的 curl。

```powershell
cargo build --locked
cargo run -- status --seconds 8    # 原生身份、位置和歌词结构
cargo run                          # 悬浮窗
cargo run -- login                 # Apple 网页登录，默认 cn
cargo run -- login --sf us
cargo run -- probe 1736268194       # 显式歌曲 ID 的在线逐字接口诊断
cargo run -- logout
```

Python 读取脚本已嵌入程序，无需安装 Python 依赖。解释器查找顺序为 `AMLYRIC_PYTHON`、可执行文件旁 `.venv/Scripts/python.exe`、当前目录 `.venv/Scripts/python.exe`、PATH 中的 `python`。`AMLYRIC_DISABLE_NATIVE` 可禁止原生读取。

原生 TTML 无需网页登录即可使用。服务器逐字歌词补充需要 `media-user-token`，由网页登录取得，并以 Windows DPAPI 加密保存在 `%LOCALAPPDATA%/amlyric/session.bin`。HTTP 凭据通过 stdin 传给 curl，不出现在命令行或诊断输出中。

`probe` 不指定 ID 时只读取当前原生歌曲 ID，读取失败会明确报错。独立 SMTC 健康观察工具保留在 `examples/playback_health.rs`；历史注入与一次性研究代码已删除，可从提交 `3b44786` 取回。

## 悬浮窗

左侧只放封面，右侧显示当前歌词及已有翻译。没有歌名、歌手、专辑名或下一句预览。默认尺寸 680 × 220 个逻辑像素；内部拖动移动窗口，边缘拖动调整宽高并保存。播放和切歌不改变用户尺寸。

原文和翻译各占一行。短句按 TTML agent 靠左或靠右，不居中；长句在独立轨道中横向滚动，逐字歌词跟随真实词时间，只有行时间的歌词及翻译按整句时长滚动，句首句尾短暂停留，不据此伪造逐字高亮。当前实际重叠的人声各占一条轨道，伴唱较小，按自身时间结束。没有 agent 的资源不猜测演唱者。

只给当前可见人声分配空间，不永久预留整首歌最拥挤片段的空轨道；远处的长句不会改变当前字号或阻止显示。主唱固定使用 29 号字，伴唱使用更小、更淡的字。空间紧张时先压缩行距、间距和垂直留白，再减小伴唱与翻译字号，不缩主唱。极多声部在极矮窗口中超过物理高度时，当前人声组按重叠区间纵向滚动；此时无法保证全部声部始终同时出现在视口中。窗口不自动增高。详见[固定窗口布局验证](docs/validation/fixed-layout.md)。

封面按原生歌曲 ID 与当前 storefront 获取，缓存于 `%LOCALAPPDATA%/amlyric/artwork`。背景从封面提取四区颜色，平滑过渡为网格渐变；文字区域限制亮度，使用实心圆角矩形承载渐变。Windows 窗口本身按同样的圆角裁剪，角外露出桌面。

动画通过 Windows 进程音频回环，在内存中分析已核实路径的 Apple Music / AMPLibraryAgent 进程树，不使用整台设备的音频回环。48 kHz 双声道分别做 4096 点 Hann 窗 FFT、1024 点步进：35–250 Hz 控制低频扩散，250 Hz–2 kHz 控制主要流动，2–16 kHz 控制局部形变。读取短暂 PCM 采样但不保存或上传音频；界面只接收三段能量。没有 BPM 或乐器识别。进程回环要求 Windows build 20348 或更高；不可用时继续使用公开应用音量表的动态反馈，不把音量值当成分频结果。音量表也不可用时使用轻微歌词活动。暂停时冻结运动，播放时过期频谱会平滑衰减。

交互只保留拖动：内部移动窗口，边缘调整尺寸，自动保存。没有锁定状态、全局快捷键、点击操作、滚轮或悬停菜单；窗口不主动获取焦点。可拖动区域会接收鼠标输入。退出可关闭启动它的终端或通过任务管理器结束 `amlyric`。

当前配置保存位置、宽度和高度；旧配置缺少高度时使用默认值。旧 `size`、`locked`、`show_next` 字段会被忽略。

字体使用内嵌 IBM Plex Sans / SC / TC，许可证为 SIL OFL 1.1，见 `assets/fonts/LICENSE-IBMPlex.txt`。

## 验证

```powershell
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
python -m unittest discover -s tests
```

48 项主程序测试、12 项 Python 测试通过，严格 Clippy 通过。另有五个需要桌面/网络/实时音频/本地歌曲缓存的手动测试，默认忽略。当前分频的实测与限制见[频谱验证](docs/validation/spectrum.md)，布局与桌面交互见[悬浮窗验证](docs/validation/mesh-overlay.md)。此前进程外读取及三轮正常退出证据见[external-reader.json](docs/validation/external-reader.json)；短时验证不代表长期稳定性或可听同步验收。

历史研究见[歌词链路](docs/research/apple-music-lyrics.md)、[原生时钟与 COM](docs/research/native-playback-followup.md)、[注入崩溃记录](docs/research/native-time-current.md)和[首版实现验证](docs/validation/README.md)；当前默认实现以本文和[进程外读取说明](docs/research/native-external-reader.md)为准。
