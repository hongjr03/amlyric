# 取舍：Windows 版的各种 trick 在 macOS 上怎么办

> **2026-11 更新**：Swift 侧的 TTML、布局、时钟、色调、调色板和网格已删除，改为链接 `crates/ffi` 的共享 Rust 核心。下表记录的是设计判断；标为「共享」的行由两端同一份实现提供，只有窗口、文本渲染、AppleScript 和缓存读取仍在 Swift。

Windows 版为了拿到**官方客户端手里的逐字歌词**，做了大量逆向。有些是必要的工程判断，有些是为了绕过 Windows 平台缺少公开接口而付出的代价。macOS 的脚本接口、窗口模型和缓存布局完全不同，所以这里不移植 hack，而是逐条判断：**哪些思想要留，哪些实现要换掉，哪些直接删掉**。

## 判断表

| Windows 版做法 | 判断 | macOS 版做法 |
| --- | --- | --- |
| 固定包哈希 + `AMP.Services.dll` 固定 RVA + `ReadProcessMemory` 扫描约 500 MiB 内存找工厂，沿 vtable 取 AdamId / 位置 / TTML / Artwork URI | **删** | 官方 AppleScript 字典：`player position`、`player state`、`current track` 及其属性、`artwork 1` 的 `data`。身份的精确 ID 来自曲目自身 MP4 文件的标准 `cnID` atom。 |
| 进程外 worker（`current_exe --native-worker`）+ 匿名管道 + 快照前后指针复核 + PID 变化退避 | **删** | 单个进程内一条串行 observation queue。worker 存在的原因是只读句柄的进程隔离，这里没有跨进程读取，自然不需要协议、超时和生命周期管理。 |
| UI Automation 找 `LyricsToggleButton`，把歌词开关切到开、等资产出现再切回（用户窗口可见时会闪一下） | **删** | 不自动改动客户端界面。只读客户端**自己已经抓取**的歌词资产；没有就只显示封面，状态栏说明原因，菜单里告诉用户如何在「音乐」里打开歌词。 |
| 扫 `INetCache` 的 `syllable-lyrics[n].json` 文件名，核对 `playParams.catalogId`，按写入时间取最新 | **留思想，换实现** | 读 `~/Library/Caches/com.apple.Music/fsCachedData` 里的 JSON **正文**：`data[].id` / `playParams.catalogId` 精确匹配，必要时用歌名+艺人+专辑+时长四字段严格校验且要求唯一命中。不依赖文件名、不读 `Cache.db` 的私有 schema、不联网、不碰凭据。 |
| `artwork.sqlite` + 资料库文件头 `hfma` + 图片 SHA-256 + 三个缓存根目录路由 | **删** | `data of artwork 1 of current track` 直接给 JPEG，系统 API 已经替我们做了身份绑定。 |
| 封面四色流动网格（四个旋转各向异性高斯**加权平均** + 正弦 warp + 一张 1200×1000 共享场按 UV 取样） | **留（移植）** | `crates/core` 生成同一张 1200×1000 场；Swift 负责上传纹理并把自己那块 clip 出来。采样窗口（zoom/drift）经 `amlyric_background_view` 取同一份 flow 状态。 |
| 封面的模糊纹理垫在流动网格下面（`artwork_field` 128×128 → 160×128，网格以 45% 叠上） | **留（移植）** | 同一份 `amlyric_artwork_field` 字节，`MeshRenderer.paint` 先画纹理、再以 45% 叠网格，静止封面也有细节和运动。 |
| 逐字高亮：先画暗色 galley，再用只涨到当前时间点的裁剪区画亮色副本 | **留（移植）** | Swift 用 CoreText 做**同一套两次绘制 + 裁剪**。旧实现是按字符插值改 `foregroundColor`，看起来是"一个字一个字淡入"，与 Windows 不一致，已删除。两层必须共用同一套对齐偏移和同一份排版结果（宽度取 core 的 `max_width`，行数用同一个 CoreText 引擎），否则亮色副本会偏到文字旁边。 |
| WASAPI 进程树回环 + 48 kHz 双声道 4096 点 Hann FFT 驱动网格背景 | **换实现，留频谱** | macOS 14.2+ 的 CoreAudio **进程 tap**（`AudioHardwareCreateProcessTap` + 私有 aggregate device）只截「音乐」自身的输出，等价于 Windows 的进程树回环、绝不是整台设备。FFT 从 `crates/audio` 移到 `crates/core::spectrum`，两端共用同一份 4096 点 Hann、1024 步进、三段 RMS 与 dBFS 映射；tap 的采样率（44.1/48 kHz）也传给分析器。首次使用请求「系统音频录制」授权。不存音频、不碰其它进程。 |
| WGPU DX12 + `DxgiFromVisual` DirectComposition 视觉，才能让预乘 alpha 正确合成淡出 | **删** | 原生 `NSWindow` + `NSView` 就是透明合成；淡出直接设 `NSWindow.alphaValue`，由 WindowServer 合成。 |
| 覆盖整个工作区的透明 HWND + GDI 圆角 region 做"输入岛"，空白穿透 | **删，换成更彻底的做法** | **每个气泡就是一个独立小 `NSPanel`**。窗口本身就等于可见区域，气泡之间的空隙根本没有窗口覆盖，点击天然落到下层应用；不需要全屏画布、不需要 region、不需要全局鼠标监听、不需要切换 `ignoresMouseEvents`。 |
| 非激活鼠标捕获、不抢前台焦点、整组拖动 | **留** | `.nonactivatingPanel` + `canBecomeKey = false`。不用阻塞式 `nextEvent(... .eventTracking)` 拖循环（会让 default 模式的 60fps Timer 停摆）；改为标准 `mouseDragged`/`mouseUp` + `acceptsFirstMouse`，锚点按按下时的位置**绝对**换算（`Drag.anchor`），丢事件也不会累积偏差；松手由 tick 轮询 `pressedMouseButtons` 兜底，和 Windows 轮询 `primary_down()` 一致。拖动期间不再冻结内容。 |
| 打游戏时让开屏幕 | **加** | 菜单「全屏应用时自动隐藏」默认开：前台应用有覆盖整个屏幕（含菜单栏）的 layer-0 窗口时 `orderOut` 全部气泡并停掉音频 tap；最大化的窗口停在 `visibleFrame`，不会误判。另有「隐藏悬浮窗」手动开关。判定函数 `FullScreen.covers` 是纯函数，离屏断言覆盖“全屏 / 最大化 / 1pt 四舍五入 / 30pt 菜单栏缺口”。 |
| 窗口不占任务栏 | **改** | Windows 的「不占任务栏」在 macOS 上等价于 `.accessory` + `LSUIElement`，结果连 Dock 和 ⌘Tab 都找不到程序、也不好退出。默认改为 `.regular`（有 Dock 图标、⌘Q 可退），`--background` 才恢复无 Dock 模式；气泡窗口本身仍然不抢焦点。 |
| 缓存位置 + 本地单调时钟插值、暂停/seek 重锚、连续 3 秒无进度即停止外推 | **留并改进** | 官方 `player position` 是活值而非陈旧缓存字段；另外把 Apple Event 往返**中点**作为采样时刻，减少事件延迟带来的偏差。停滞保护与重锚规则照搬。 |
| TTML 模型：混合文本、词间空格、真实逐字时间、agents、翻译、伴唱独立生命周期、不虚报质量 | **留（移植）** | 直接使用 `crates/core` 的 TTML 模型；FFI 把逐字进度换算成 UTF-16 单元，Swift 仍按字符着色（只改颜色，不改排版）。 |
| 气泡布局：64pt 封面锚点、29/18/14 字号、共同边对齐、上下生长、240 ms 停留 + 180 ms 淡出、reduced motion、seek 重建 | **留（移植）** | `crates/core::layout` 输出 `Scene`；`WindowPool` 按稳定 id 对账窗口。布局和窗口彻底解耦，可以脱离桌面跑检查。 |
| 封面派生多声部固定色调（CIEDE2000 精确 max-min 搜索，近纯色封面用明度阶梯 + 网格尺度） | **留思想，简化实现** | 直接使用 `crates/core` 的 CIEDE2000 max-min 实现；两端读同一份 64×64 封面像素，因此同一首歌得到同一组色。 |
| 内嵌 IBM Plex Sans / SC / TC，并给 CJK 加 `y_offset_factor = 0.495` 基线 hack | **删** | SF + 苹方按 Unicode 区间分 run（`NSFont.systemFont` 的 CJK 回退会掉权重，且带 UI tracking）；汉字 advance 保持 1.0em，和 Plex SC 一致。行高由共享核心的 1.4em 契约决定，平台不再自己加行距。 |
| 按 `galley.rect ∪ mesh_bounds`（**字形墨迹**边界）定盒并居中 | **改契约** | 两端都改成**行框契约**：宽 = 最大行 advance，高 = 行数 × 1.4em；平台只上报 advance 与行数，不再测墨迹。同一个换行结果得到同一个盒，墨迹在盒内由各平台自然居中；离屏断言仍要求墨迹中心落在气泡中心 ±2pt。 |
| 不登录、不联网、不读凭据、不注入、不写目标内存、不保存歌词正文 | **留** | 全部只读；不发起网络请求；不解析 token / cookie；歌词 TTML 只在内存里，诊断只输出结构计数。 |
| 没有歌词时不显示"暂无歌词"气泡，只留封面 | **留** | 气泡区保持干净；原因放到状态栏和 `status` 诊断里，不假装成歌词。 |
| 配置只存封面锚点和气泡宽度，忽略旧固定窗口字段 | **留** | 锚点改成**全局 AppKit 坐标**，跨屏拖动不会把气泡绑死在主显示器上；不需要迁移旧窗口位置。 |

## 为什么歌词仍然来自客户端缓存

macOS 上并没有公开的逐字歌词接口：

- AppleScript 的 `lyrics` 属性是纯文本，且流媒体曲目为空；
- `MusicKit` 只暴露 `hasLyrics`，不返回 TTML；
- `amp-api.music.apple.com/v1/catalog/.../syllable-lyrics` 需要 developer token（实测无 token 返回 401），抓 token 等于把网页私有接口和凭据链条重新引入；
- `MediaRemote` 是私有框架，也不提供歌词。

而「音乐」自己的歌词视图会把 `songs?...&include=syllable-lyrics` 的响应（含 `ttmlLocalizations`）写进它的 `NSURLCache`。所以**沿用 Windows 版最正确的那个判断：歌词资产由客户端自己负责获取，我们只读它已经拿到的那一份**。区别是 macOS 的响应正文自带精确 ID 和元数据，不再需要按文件名猜、不再需要校验二进制哈希。

代价必须说清楚：**客户端没抓过歌词时，这里只有封面**。我们没有复刻 Windows 那种偷偷点按钮的预热，也拒绝了抓 token 联网补词。菜单里的「歌词没有出现？」会解释如何让客户端准备歌词；一旦客户端写入缓存，悬浮窗会在几次轮询内自动出现，不需要重启。

## 已知边界

- 流媒体曲目没有本地文件，`cnID` 不可用；此时用四字段严格校验 + 唯一性判定，**不做模糊搜索、不用 ISRC/时长单独识曲**。Apple 自己的请求用 `filter[equivalents]`，因此即使 `cnID` 存在，也可能与响应 ID 不同；精确 ID 未命中时仍允许严格元数据兜底。兜底比较统一 NFC 规范化（`Maîtrise` 这类分解/预组合差异），并允许专辑名一侧带 Apple 的版本后缀（`(Deluxe Edition)`）；多张同专辑版本用 `track number` 打破平局，仍要求唯一。
- 时间来自 AppleScript 轮询 + 本地插值，不是播放器内部时钟；不承诺毫秒级可听同步。
- 每个气泡窗口每次重画整块表面（背景、纹理、文字），`BubbleView.draw` 会先清掉 AppKit 的脏矩形裁剪，否则窗口尺寸变化时旧内容会留在边上。
- 圆角外的四个小方角仍属于窗口矩形：`NSView.hitTest` 在那里返回 `nil` 不接受点击，但 AppKit 没有 HWND region 的等价物，这几个角不会把点击继续传给下层应用。这是相对 Windows 版唯一的交互退化。
- Apple Events 需要自动化授权；打包成 `.app` 时 `Info.plist` 带 `NSAppleEventsUsageDescription`。从终端直接运行时继承终端的授权。
- 伴唱在客户端数据里写作 `(My baby)`（括号挂在第一个/最后一个音节上）。`x-bg` 角色已表明伴唱身份，气泡也独立且小一号，因此解析末尾会去掉**包住整段**的成对括号（`()` `（）` `[]` `【】`，伴唱翻译同样处理），并按去掉后的正文重算音节字节范围，逐字擦亮不受影响；不成对的括号、主唱自己的括号保持原样。
- 日语的假名注音（ruby）目前只保留正文：`<rt>`/`<rp>`、`ttm:role="x-ruby"` 这类“读音标注”在解析阶段被识别并丢弃，避免把注音拼进正文（Windows 版共用同一套解析，行为一致）。要在汉字上方显示小字注音，需要额外的行框高度、注音 run 的排版与逐字时间对齐，等有真实样本再定。
- 背景只跟随「音乐」进程自己的音频；tap 不可用（未授权、系统早于 14.2、客户端未在播放）时没有任何频段响应，也不再用歌词活动替身。暂停时冻结。
- 没有菜单/快捷键控制播放、没有锁定状态、没有手动延迟调整，与 Windows 版一致。

## 结构

```
crates/core + crates/ffi  模型、TTML、时钟、几何、调色板、色调、网格（Rust，两端共用）
Sources/AmlyricCore/      共享核心的 Swift 封装（CoreFFI）+ 平台侧：缓存、身份、配置、文本渲染、封面解码
Sources/AmlyricApp/       AppKit：窗口池、绘制、拖动、状态栏、CLI
Sources/AmlyricChecks/    macOS 边界断言（缓存、cnID、AppKit 渲染、FFI 集成）
Tests/AmlyricCoreTests/   标准 XCTest 包装（需要完整 Xcode）
```

`AmlyricCore` 不依赖窗口；`LayoutEngine` 输出纯 `Scene`；`WindowPool` 把 `Scene` 对账成窗口。这样布局、时钟、解析、缓存都能在无桌面的环境下验证。
