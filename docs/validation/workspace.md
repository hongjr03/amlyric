# Workspace 与缺失歌词显示验证

本轮把实现拆成四个 crate，统一普通模块为 `name.rs` 配 `name/`，去掉缺失歌词文案及其气泡，并精简退役或重复的测试。结构化记录见 [workspace.json](workspace.json)。

- 根 `amlyric` 保留 CLI、窗口、封面与配置；`amlyric-lyrics` 封装 TTML/时间模型；`amlyric-playback` 封装原生读取、同 exe worker、状态发布和插值；`amlyric-audio` 封装进程音频/FFT。三个库均单独执行 `cargo check --locked -p <name> --lib` 成功。
- 所有普通 `mod.rs` 已移除，`src/overlay.rs` 和 `crates/playback/src/native.rs` 使用相邻目录承载子模块。库入口为 `lib.rs`。
- 当前项没有 TTML 时不生成状态文字、背景或鼠标命中气泡，只保留封面。`status` 的 `no_lyrics` 状态仍用于诊断；未启动客户端与读取不可用提示保留。
- 删除旧固定窗口 `corners.py`、`resize.py`、`drag.py`；原拖动辅助函数提取到 `win32.py`。删除独立模拟 region 实验，只保留供当前 Rust 检查使用的跨进程背景宿主。删除退役账号命令测试及失效缓存夹具；重复伴唱断言并入独立时序覆盖。读取一致性、资源隔离、词时间、暂停/跳转和真实桌面检查保留。

## 自动与桌面检查

`cargo fmt --all --check`、`cargo test --workspace --locked --all-targets`、严格 workspace Clippy、debug/release 构建均通过。共 **57 项单元测试、3 项真实子进程测试通过，5 项桌面/实时检查默认忽略**。

六场景真实 Rust 气泡检查通过，覆盖四角基准、并发声部、封面/歌词拖动、跨侧切换、真实空白穿透与焦点。首轮由工具 60 秒上限打断，随后完整重新运行并取得六场景结果；未把不完整首轮计为成功。

独立进程背景上的六档桌面 alpha 检查通过，实际 RGB 混合最大误差为 `1.2/255`。`no-lyrics` 场景使用同一个 Rust 视觉夹具：`surfaces=[]`，封面 `64×64` logical px，200% DPI 下 HWND 区域只有一个 `128×128` 封面分量；没有空气泡。该项是结构/区域检查，没有宣称人类视觉验收。

之前缺封面的 Store 资源 `3CC3BF0D-32C4-4C4B-88F7-7C62636D580E` 也通过正式本地读取及解码，输出 `128×128`。拆分后实时状态仍能取得原生身份、播放进度与封面键；本次末尾自然切换后的样本没有 TTML，未用它声称歌词加载成功。

## 客户端主动请求

[按需加载调查](../research/lyrics-demand.md)记录了缺少 TTML 的原生样本和哈希门禁下的客户端调用链。已定位歌词视图 → Player slot 49 → GetLyrics 协程 → 命令 5028 → 现有 mediaAppClient 的路径。外部身份、请求/响应协议和当前项回填尚未实证，生产没有增加主动请求或接口补词。

## 生命周期与限制

正常关闭旧 debug 悬浮窗以替换 exe。期间另一个 release 实例启动且配置位置更新，因此未恢复开始时的旧坐标；最终替换保留关闭前的最新配置，窗口重新可见、焦点保持。具体 PID、锚点和哈希见 JSON 的 lifecycle 字段。没有发送播放控制。

这轮验证不覆盖长时间稳定性、混合 DPI/跨显示器、所有客户端资源与外部资料库，也不证明可听同步精度或主动请求可行性。
