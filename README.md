# amlyric

Apple Music for Windows 的桌面歌词悬浮窗。

默认通过进程外只读方式读取官方客户端现有的 Player 模型，取得原生歌曲 ID、队列项、播放状态、缓存位置和 TTML。应用不加载 Frida，也不需要实验开关；不使用 SMTC/search 自动替代原生身份。

手动延迟调整已删除，包括偏移配置、`Ctrl+Alt+[` / `Ctrl+Alt+]` 和提示。旧配置里的偏移字段不再生效。

## 读取与歌词链路

- 当前只读布局支持 Apple Music **`1.1792.39682.0 x64`**。先核对安装版本和 `AMP.Services.dll` SHA-256，再以查询与读取权限打开进程。未知版本报告源不可用，需要重新核对布局。
- 分批扫描已提交的可读写私有内存，只寻找已验证的 Player 工厂类型；完成扫描且只有一个有效工厂后，沿 `Current → NowPlayingItem → ContentDescriptor` 取得 AdamId。不会从旧队列对象、时间邻近或缓存顺序推断当前歌曲。
- 复制前后复核对象类型、Player、播放项、队列 ID、描述符、状态和歌词句柄；不一致样本不发布。这是有校验的外部快照，不是客户端内部的原子事务。
- 原生歌词只有行级时，使用登录会话请求 Apple `/syllable-lyrics`；逐字资源缺失时请求普通歌词。选择完整的一份时间轴，不拼接不同资产；行级结果不会覆盖 Word 结果。
- 缓存使用 `lyrics/v2/<storefront>/<songId>.json`，校验解析版本、地区、歌曲与文本时间范围。临时网络失败在同曲内退避重试，保留可显示的歌词；切歌、播放源消失和会话重载使旧请求失效。
- TTML 保留混合文本、词间空格、嵌套 span、实体、翻译及独立背景人声数据。主歌词按真实音节时间填充，间隙保持；行级歌词整行高亮。当前布局仍以主唱行为主。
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

## 快捷键

| 快捷键 | 作用 |
|---|---|
| `Ctrl+Alt+L` | 锁定 / 解锁，解锁后可以拖动 |
| `Ctrl+Alt+Q` | 退出 |

字体使用内嵌 IBM Plex Sans / SC / TC，许可证为 SIL OFL 1.1，见 `assets/fonts/LICENSE-IBMPlex.txt`。

## 验证

```powershell
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
python -m unittest discover -s tests
```

31 项主程序测试、12 项 Python 测试通过。清理后重新构建并运行正式 `status`，初始化后持续返回 `native / ready`，当前歌曲解析出 22 行歌词，见[清理后读取记录](docs/validation/cleanup-status.jsonl)。悬浮窗已重建并启动。此前三轮正常退出验证见[实测记录](docs/validation/external-reader.json)。这些窗口内播放器均处于暂停状态，尚未验证播放推进、切歌、seek、可听同步或长时间稳定性。

历史研究见[歌词链路](docs/research/apple-music-lyrics.md)、[原生时钟与 COM](docs/research/native-playback-followup.md)、[注入崩溃记录](docs/research/native-time-current.md)和[首版实现验证](docs/validation/README.md)；当前默认实现以本文和[进程外读取说明](docs/research/native-external-reader.md)为准。
