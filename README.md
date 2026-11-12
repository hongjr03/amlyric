# amlyric

Apple Music for Windows 的桌面歌词悬浮窗。正式运行链路全部使用 Rust，不需要 Python；通过进程外只读方式获取官方客户端现有的歌曲身份、状态、缓存位置和 TTML。

**macOS 版见 [`macos/`](macos/README.md)**：用官方 AppleScript 字典、客户端自己的歌词缓存和独立的透明 `NSPanel` 气泡重写，不移植内存读取、UI Automation 预热、DirectComposition 或回环 FFT 这些 Windows 平台 hack。逐条取舍见 [`macos/DESIGN.md`](macos/DESIGN.md)。

## 构建与运行

需要 Windows x64、支持 DX12 的显卡和 Rust。程序无需额外登录，也不依赖 curl、WebView2 或 Python；Apple Music 客户端自己负责账号与资源获取。

```powershell
cargo build --locked
cargo run                         # 悬浮窗
cargo run -- status --seconds 8    # 原生身份、位置和歌词结构
cargo run -- doctor                # 从客户端文件派生布局并打印
```

构建后可直接运行 `target/debug/amlyric.exe`，或使用 `cargo build --release --locked` 构建发布版本。字体与读取 worker 均包含在同一个 exe 内。`AMLYRIC_DISABLE_NATIVE` 可禁止原生读取；旧 `AMLYRIC_PYTHON` 设置已移除。

直接启动即可使用客户端当前项已有的同步歌词和已验证的本地封面。独立网页登录、会话存储、目录接口补词和 CDN 封面下载已移除；程序不再读取旧的 `session.bin`、接口歌词缓存或自行下载的封面缓存。

## 歌曲与歌词

- 只读布局不按版本钉死：接口方法序取自客户端随包的 `AMP.Services.winmd`，vtable 由 `AMP.Services.dll` 的 MSVC RTTI 定位，字段偏移由对应 getter 反汇编得到（`native/{image,metadata,layout}.rs`）。派生结果必须自洽（字段相邻关系、vtable 唯一、偏移范围），否则报告源不可用而不是猜。`amlyric doctor` 会打印派生结果。
- 读取 worker 由同一个 exe 的内部模式运行，只申请查询与读取权限。分批寻找唯一有效工厂，再沿 `Current → NowPlayingItem → ContentDescriptor` 取得 AdamId，复制后复核身份、类型、状态和歌词句柄。无注入、远程调用或目标内存写入。
- 原生当前项是身份来源；SMTC、目录搜索、缓存顺序、ISRC 和邻近时间都不会替代它。独立 SMTC 诊断保留在 `examples/playback_health.rs`，不进入正式链路。
- 歌词优先跟随当前项 TTML：客户端有真实逐字时间就显示逐字，只有逐行就显示逐行，更新或撤回也跟随客户端。没有独立接口、时间轴拼接或虚构逐字时间。
- 客户端把“抓取歌词”和“装进当前项”分成两步：当前项还没有 TTML 时，按原生 AdamId 精确读取客户端自己已经落盘的同一份歌词资产（`lyric_source=client_cache`），不点客户端界面、不联网、不登录。两者字节一致性已核对。
- 本程序**不改动客户端界面**，也不代替用户打开歌词页。歌词只来自客户端自己已经抓取并安装的资产：客户端把某首歌的歌词装进当前项，或写进自己的 HTTP 缓存，本程序在几次轮询内就会显示；两者都没有时只显示封面，`status` 的 `lyric_source` 说明来源。详细边界见[歌词来源](docs/research/lyrics-demand.md)。
- 当前项没有可用歌词时只显示封面，不显示“暂无歌词”提示或空气泡。`status` 的 `lyric_source` 会标明本次来自原生还是客户端缓存。
- TTML 保留混合文本、词间空格、翻译（头部 `<translation>` 与行内 `ttm:role="x-translation"`，中文优先；头部翻译里嵌的 `x-bg` 段落归到对应伴唱）、agents、重叠主唱和独立伴唱；零长音节按合法处理，反向时间轴仍拒绝。原生读取与解析结果仅在内存复用，不保存歌词正文或认证信息。

时间仍来自**客户端缓存位置和本地单调时钟插值**，暂停和 seek 重锚定，连续 3 秒没有进度更新时停止外推。该字段约每秒更新一次（毫秒精度），采样时刻取相邻两次观测的中点，因此锚点误差约为半个轮询间隔；客户端自己的逐字渲染用的是同一个锚点。外部快照不是播放器内部原子事务，不承诺毫秒级可听同步精度。

## 悬浮窗

以封面为锚点，当前原文、翻译和伴唱分别显示为气泡。主唱固定 **29 号字**、伴唱 18、翻译 14；完整长句自然换行。顶部以封面顶边为基准，原文顶边对齐，翻译位于上方，换行与后续气泡向下展开。底部以封面底边为基准，原文底边对齐，翻译位于下方，向上展开。封面固定为 **64 × 64 px**，与单行主唱气泡等高，原文换行不会改变封面尺寸。

所有气泡和封面使用 14 px 圆角，气泡统一横向内边距 14 px、纵向 8 px，封面到气泡也间隔 14 px。原文与翻译、同组主唱与伴唱间隔 4 px，不同主唱组间隔 10 px。位于屏幕左侧时整组左对齐，右侧整组右对齐；上方向下生长、下方向上生长。拖动封面或任一气泡移动整组，松开后重新确定方向。配置保存封面锚点和气泡宽度，旧窗口位置会迁移，不再使用旧的固定宽高。

多声部时每个声部有固定的封面派生色调（按 CIEDE2000 在真正共现的声部之间取最大间距），近纯色封面改用明度阶梯加网格尺度区分；单声部保持原样。同时演唱的声部独立进出，伴唱可以晚于主唱结束。唱完先以完整透明度停留 240 ms，再用 180 ms 淡出；淡出后释放占位，其余气泡平滑收拢。新句仍按真实开始时间进入，跳转不会补播已结束的句子。暂停冻结歌词时钟和背景，进出/让位动画允许收敛；跳转直接重建当前声部。Windows 关闭客户端动画时保留短暂停留并直接移除。窗口通过 WGPU DX12 的 DirectComposition 表面进行逐像素透明合成。

透明承载窗口覆盖当前显示器工作区，只有封面和可见气泡的圆角联合区域接收鼠标，空白穿透到下方应用。整组拖动使用非激活的原生鼠标捕获，不抢前台焦点，不再提供旧矩形窗口的边缘缩放。见[气泡实现验证](docs/validation/bubbles.md)及[交互原型](docs/design/bubbles/README.md)。

封面沿当前项现有的 Artwork URI 读取，Apple DLL 和系统 URI 实现都核对已验证的哈希；URI 尚未缓存时按未命中处理。原生资料库 ID `1`/`2` 分别对应客户端 Store/Radio 缓存，这两条路还需通过已验证的 `AMPLibraryAgent.exe` 哈希检查；其它 ID 根据 Windows Music 已知文件夹发现 `Apple Music/*.musiclibrary`，要求资料库文件头 ID 唯一匹配。随后按原生图片 UUID 查只读 `artwork.sqlite`、校验本地文件哈希。自定义外部资料库、其它 URI 或未知格式暂不支持，未命中保留中性封面；不默认地区、不猜图片、不联网回退。四区颜色驱动圆角网格背景。音频来自核实路径的 Apple Music / AMPLibraryAgent 进程树回环，只在内存分析，绝不使用整台设备回环。48 kHz 双声道做 4096 点 Hann FFT、1024 步进，环形缓冲区存 mid/side，因此一次变换同时给出分段能量与立体声宽度。谱通量（Böck）就是 onset 包络：按住最近 3 秒的最强通量归一化后驱动一次打击——快起（120/s）、约 0.3 s 落回（9/s），实测样本到提亮过半 17 ms；谱质心给音色，平滑 chroma 的余弦距离给和声变化。其余都是慢层：分段能量、立体声宽度、电平；配色随和声变化连续转动，色团每 24 s 缓慢绕一圈。不做测速、不对网格，因此不存在倍/半速估错整段打错拍这类问题。视觉映射固定 -85 至 -15 dBFS，静音仍为零。背景场在 Windows 上由一次 WGSL pass 画进 512×427 的离屏纹理（macOS 与无 GPU 的测试回退到 128×107 的 CPU 网格），两条路径读同一份共享参数。暂停冻结。参数与出处见[可视化骨架](docs/design/visualisation.md)。回环要求 Windows build 20348+，不可用时只用应用音量表，不再用歌词活动补位（macOS 版同步删除了这条 fallback）。界面只接收 9 个标量，音频不保存、不上传。见[频谱验证](docs/validation/spectrum.md)。

没有歌名、歌手、专辑名、下一句预览、菜单、点击操作、滚轮、全局快捷键、锁定状态或手动延迟调整。窗口不主动获取焦点。配置忽略旧偏移/锁定/固定宽高等字段。退出可关闭启动终端或结束 `amlyric`。

字体内嵌 IBM Plex Sans / SC / TC，SIL OFL 1.1，见 `assets/fonts/LICENSE-IBMPlex.txt`。

## 项目与验证

Cargo workspace 包含五个 crate：根 `amlyric` 负责窗口和入口，`crates/core` 负责 TTML、时间模型、播放时钟、气泡几何、封面调色板、声部色调与背景流动，`crates/ffi` 把同一套核心暴露成给 macOS 用的 C ABI，`crates/playback` 负责原生读取、worker 和播放状态，`crates/audio` 负责进程音频分析。普通模块统一采用 `a_mod.rs` 配 `a_mod/`，crate 入口为 `lib.rs`。职责和数据流见[架构说明](docs/architecture.md)，检查命令与桌面测试见[开发说明](CONTRIBUTING.md)。

```powershell
cargo fmt --all --check
cargo test --workspace --locked --all-targets
cargo clippy --workspace --locked --all-targets -- -D warnings
```

本次拆分与精简测试的结果见[workspace 验证](docs/validation/workspace.md)，免登录本地资源实测见[客户端资源验证](docs/validation/client-resources.md)。另有 5 项需要桌面或实时客户端/音频的测试默认忽略。旧 Python 读取器及其测试已删除；`tests/desktop/` 中只保留当前气泡检查及共用辅助代码，不是运行依赖。

当前证据见[验证索引](docs/validation/README.md)，历史调研见[文档索引](docs/README.md)。升级兼容与 agent IPC 的实测结论见[升级兼容调查](docs/research/agent-ipc.md)。历史 Frida 实验曾崩溃，具体触发点仍未查明；生产代码已移除该路径。短时检查不等于长期稳定性或可听同步验收。
