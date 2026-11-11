# amlyric for macOS

Apple Music（「音乐」）的桌面歌词悬浮窗 macOS 实现。**完全只读**：不登录、不联网、不读取凭据、不注入、不修改客户端界面。歌词来自「音乐」自己已经抓取并缓存的 TTML；播放状态与封面来自它的官方 AppleScript 字典；背景动效的频段来自只对「音乐」进程的音频 tap（不录音、不落盘、不碰其它应用）。

与 Windows 版逐条对照的取舍见 [DESIGN.md](DESIGN.md)，验证记录见 [docs/validation.md](docs/validation.md)。

## 构建与运行

需要 macOS 14+、Swift 工具链（CommandLineTools 即可，不需要完整 Xcode），
以及 `cargo` 或 `nix`：共享核心是 Rust，编译成静态库后由 Swift 包链接。

```bash
cd macos
./Scripts/build-ffi.sh             # 构建 crates/ffi 的 libamlyric_ffi.a
swift build                        # 或者 swift build -c release
./.build/debug/amlyric             # 悬浮窗
./.build/debug/amlyric status --seconds 8
```

打成可双击运行的 app（带自动化权限说明、`LSUIElement`）。脚本会先构建共享核心：

```bash
./Scripts/make-app.sh
open dist/Amlyric.app
```

首次使用会请求「自动化 → 音乐」授权。从终端运行则继承终端的授权。Info.plist 里已声明 `NSAppleEventsUsageDescription`。

## 命令

| 命令 | 作用 |
| --- | --- |
| `amlyric` | 悬浮歌词窗 |
| `amlyric status [--seconds 8]` | 只读诊断：身份、播放位置、歌词结构与来源（JSON 行，无歌词正文） |
| `amlyric audio [--seconds 6]` | 只读诊断：进程音频 tap 的状态与三个频段（`--pid` 只用于测试别的进程） |
| `amlyric cache` | 审计客户端已缓存的歌词资产，只输出 ID／名称／时长／行数／时间单元数 |
| `amlyric display` | 打印屏幕列表、全局锚点、选中屏幕与局部锚点（多屏排查） |
| `amlyric demo` | 合成场景预览，完全不读取「音乐」 |
| `amlyric pipeline` | 用固定假源跑完整链路（缓存 → TTML → 布局 → 窗口），用于桌面验证 |
| `amlyric render [路径]` | 离屏渲染真实气泡预览 PNG（同时导出 `-mesh.png` 网格纹理），不需要屏幕录制权限 |
| `amlyric selftest` | 16 项内置检查，无需 Xcode/XCTest |
| `amlyric help` | 用法 |
| `--no-status-item` | 隐藏菜单栏图标 |

检查：

```bash
./.build/debug/amlyric selftest                  # CommandLineTools 即可
swift test                                     # 需要完整 Xcode（同一个断言套件）
```

配置保存在 `~/Library/Application Support/amlyric/config.json`，只有三项：封面锚点（全局 AppKit 坐标）、气泡宽度、以及「全屏应用时自动隐藏」（旧配置缺这一项时按开处理）。以下环境变量只用于诊断，生产环境不要设置：

| 变量 | 作用 |
| --- | --- |
| `AMLYRIC_CACHE_DIR` | 把缓存读取指向别的目录 |
| `AMLYRIC_ALLOW_MULTIPLE=1` | 绕过单实例文件锁 |
| `AMLYRIC_RENDER_LIVE_COVER=1` | `render` 用「音乐」当前封面配色 |
| `AMLYRIC_RENDER_TEXT` / `_SUNG` / `_HANT` / `_HEIGHT` | 用任意字符串、已唱单元数、繁中字体、气泡高度离屏渲染一张气泡 |
| `AMLYRIC_DUMP_FRAMES=1` | 启动 3 秒后打印每个窗口与其 `contentView` 的 frame／bounds／alpha |
| `AMLYRIC_DUMP_PNG=<目录>` | 把每个气泡**自己画出来的那一位图**写成 PNG（用来区分"我们的绘制"和"合成器/截图"） |
| `AMLYRIC_STATUS_INTERVAL` | `status` 的采样间隔秒数 |
| `AMLYRIC_AUDIO_STATE=<文件>` | 悬浮窗每秒把 tap 状态、三个频段、峰值、是否隐藏写进这个 JSON |
| `AMLYRIC_TRACE=<文件>` | 每帧追加一行：每个窗口的 frame、窗口内文字块原点、场景 rect 与计划宽度（用来量抖动） |

同一时间只允许一个悬浮窗实例，用 `~/Library/Application Support/amlyric/instance.lock` 的文件锁判定，所以 `.app` 和终端里直接跑的裸二进制也不能同时开——两层气泡叠在一起看起来就像"字在气泡里抖"。

**Dock 图标**：默认就是普通 macOS app（`.regular`），Dock 和 ⌘Tab 里都能看到，⌘Q 或 Dock 菜单可退出；所有气泡仍是 `.nonactivatingPanel`，正常使用不会抢焦点。启动时会把前台应用还回去一次。需要完全后台、无 Dock 图标时加 `--background`（对应 Windows 版「不占任务栏」的行为）。

拖动封面或任一气泡可整组移动，松手后重新判定方向并保存锚点；拖动是逐鼠标事件平移窗口，不依赖定时器重排。

## 歌词从哪来

1. `AppleScriptMusicSource` 用官方字典取 `player position` / `player state` / `current track` 元数据 / 封面数据。
2. 曲目有本地文件时，从其 MP4 `cnID` atom 读出精确 Adam ID；流媒体曲目没有文件。
3. `ClientCache` 读 `~/Library/Caches/com.apple.Music/fsCachedData` 中客户端自己的 `syllable-lyrics` 响应 JSON，先按精确 ID 匹配；未命中（含 `filter[equivalents]` 造成的等价 ID）时，用歌名＋艺人＋专辑＋时长四字段严格校验且要求唯一。比较前统一做 NFC 规范化，并允许专辑名一侧带 Apple 的版本后缀（`马拉美的星期二` 对 `马拉美的星期二 (Deluxe Edition)`）——本机文件里的 `cnID` 与缓存里同一个 id 空间并不重合，这一层兜底才是本地文件的实际命中方式。多张同专辑版本靠 `track number` 打破平局，仍要求唯一，不做模糊搜索。
4. 共享 core 解析官方 TTML，保留逐字时间、翻译、agents、重叠主唱与独立伴唱。**伴唱的括号会被去掉**：客户端把伴唱写成 `(My baby)`（`x-bg` 里逐字挂着括号），角色本身已经表明是伴唱、气泡也已经独立且字号更小，所以只去掉**包住整段**的成对括号（含伴唱翻译），不成对的括号和主唱自己的括号都保留。
4b. 日语的**假名注音（ruby/`<rt>`）目前丢弃**：注音文本不会被拼进歌词（不会出现「漢字かんじ」），但也还不显示在汉字上方，行内只显示正文；`amlyric cache` 的 `ruby` 字段可以找出哪些歌带注音标记。
5. 共享 `PlaybackClock` 在两次 Apple Event 之间用单调时钟插值，暂停/seek 重锚，进度停滞 3 秒后停止外推。
6. 共享 `layout::Plan` 产出气泡几何，`WindowPool` 把每个气泡变成独立的小 `NSPanel`。
7. `MusicAudioTap` 用 macOS 14.2+ 的 CoreAudio **进程 tap** 只截「音乐」自己的输出，交给共享 core 的 4096 点 Hann FFT，低/中/高三段驱动背景动效；峰值驱动整体强度。首次使用会请求「系统音频录制」授权（`NSAudioCaptureUsageDescription`）。

**重要**：macOS 没有公开的逐字歌词 API。客户端没抓过歌词时，悬浮窗只显示封面，不会编造、不会联网补词、也不会偷偷点开客户端的歌词按钮。在「音乐」里打开「窗口 → 歌词」后，客户端会把资产写入自己的缓存，这里会在几次轮询内自动显示。菜单栏的「歌词没有出现？」有同样说明。

## 界面行为

与 Windows 版保持一致：封面固定 64×64、主唱 29pt / 伴唱 18pt / 翻译 14pt，行框统一为 1.4×字号（宽取最大行 advance，高取行数 × 1.4em）；每组以封面为锚点，共同一侧对齐，上方向下生长、下方向上生长；唱完先完整停留 240 ms 再 180 ms 淡出，淡出后才让位；拖动封面或任一气泡可整组移动，松手重新判定方向；遵守「减少动态效果」；跳转不会补播已结束的句子。每个声部有封面派生的固定色调。

逐字高亮与 Windows 相同，是**两次绘制 + 裁剪**：先整句画暗色，再用一条只涨到当前时间点的裁剪区把亮色副本揭出来，所以字符在自己开始的那一刻整块切换，正在唱的那个字被从左到右擦亮；不是每个字符各自淡入。

背景也是同一套两层：封面自己的模糊纹理（`crates/core` 的 `artwork_field`，128×128 源 → 160×128 场）在下，四色流动网格以 45% 叠在上面，两者共用同一张 1200×1000 场和同一组 zoom/drift 采样窗口（`amlyric_background_view`）。所以静止封面也在动，且和 Windows 版逐帧同源。

**打游戏时不占屏幕**：菜单栏「全屏应用时自动隐藏」（默认开）会在**全屏**应用位于前台时把整组气泡 `orderOut` 掉并停掉音频 tap，回到桌面立即恢复；它只认真正占满屏幕（含菜单栏）的窗口，普通最大化的窗口不会触发。另有「隐藏悬浮窗」可随时手动收起/恢复。

**动效只由「音乐」自己的音频驱动**：`bands` 来自进程 tap 的三段 RMS（35–250 Hz / 250 Hz–2 kHz / 2–16 kHz），`level` 来自同一路的峰值。没有音频就没有频段响应——不再用“歌词活动”当替身（那条 fallback 已删除）。暂停时整块背景冻结。tap 没建立起来时菜单栏会直接写出原因（等待「音乐」／需要「音频录制」授权／具体错误码）。

点击穿透不是靠区域裁剪实现的：每个气泡是一个独立窗口，空隙处根本没有窗口。淡出用 `NSWindow.alphaValue`，不需要自定义合成器。窗口使用 `.nonactivatingPanel`，不抢焦点、`canJoinAllSpaces`、`fullScreenAuxiliary`。

## 技术栈

Swift 5.9 / SwiftPM，AppKit + CoreGraphics + Foundation + CoreText（经 AppKit）。包链接 `crates/ffi` 的共享 Rust 核心静态库；窗口、文本渲染、AppleScript 与缓存读取仍在 Swift 侧。没有第三方 Swift 依赖，没有 Python/WebView/网络客户端，也没有 SQLite 依赖（缓存正文是纯 JSON 文件）。
