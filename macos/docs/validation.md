# macOS 版验证记录

环境：macOS 27.2 (26B123)，Apple Silicon，Swift 6.4 / CommandLineTools（无完整 Xcode），「音乐」在运行且账号已登录。所有检查都只读；未提交歌词正文、封面字节或凭据。

## 1. 构建与自检

```
swift build                        # 通过（仅有 CommandLineTools 框架搜索路径警告）
./.build/debug/amlyric selftest    # 34/34 checks passed
```

`swift test` 在这台机器上不可用：只有 CommandLineTools，SDK 里没有 `XCTest` / `Testing` 模块，GitHub 也不可达，装不了替代依赖。因此断言套件放在 `AmlyricChecks`（纯 Swift），由 `selftest` 和 `Tests/AmlyricCoreTests` 的 XCTest 包装共用；有完整 Xcode 的机器可直接 `swift test`。

覆盖：TTML 解析 14 项（duet/agents、伴唱独立生命周期、未定时容器、preserve/trim、混合文本与实体、词间空隙、空元素、畸形文档拒绝、行级不等于逐字、翻译与命名空间、时间格式、真实 Word 文档形状）、缓存 4 项（两种响应形状、精确 ID、等价 ID 元数据兜底、歧义与垃圾文件拒绝）、`cnID`、时钟 2 项、布局 4 项（四方向基线、停留/淡出/reflow、seek、换行封面不变）、声部色调、配置隔离读写、AppKit 文本测量与逐字着色、封面/调色板/网格方向 3 项（离屏像素）、文字墨迹居中 1 项（离屏像素）、网格暗带与共享场 1 项、以及一条从假源经缓存/TTML 到发布状态的端到端流水线。

## 2. 真实客户端资源

`amlyric cache` 审计本机「音乐」自己的 `fsCachedData`，7 份官方歌词响应全部解析成功：

| 类型 | 资产数 | 行数范围 | 时间单元 |
| --- | ---: | --- | --- |
| `Word`（逐字） | 2 | 33 / 40 | 192 / 251 |
| `Line`（逐行） | 5 | 34–43 | 0 |

包含 `m:ss.mmm` 定时、`<div>/<p>` 嵌套、`itunes:key`、`ttm:agent`、空的 `<translations/>`、词间空格等真实形状；逐字与逐行质量按内容判定，没有把接口名称当质量保证。

## 3. 实时播放链路

`amlyric status --seconds 4`（只读 JSON 行，节选字段）：

```json
{"phase":"ready","source":"music_app_scripting","persistent_id":"D4E6873AF4E2D43F",
 "playing":"playing","position_ms":34152,"duration_ms":275069,
 "lyric_source":"client_cache","lyric_match":"verifiedMetadata",
 "quality":"line","lines":34,"timed_units":0,"artwork":true,"cache_assets":7}
```

- 位置随播放连续推进（34152 → 35017 → 35722 … ms），Apple Event 往返中点作为采样时刻；
- 该曲目无本地文件，`catalog_id` 为空，走四字段严格校验且唯一命中；命中的资产 ID 与歌名、时长完全一致；
- 换成客户端尚无歌词资产的曲目时，`phase` 变为 `no_lyrics`，窗口只剩封面，没有出现「暂无歌词」气泡。

## 4. 窗口与几何

`CGWindowListCopyWindowInfo` 枚举真实窗口（Quartz 全局左上坐标，点）：

合成场景 `amlyric demo`，5 个窗口：

```
cover      x=48   y=740  64x64
lead       x=126  y=706  400x98
translation x=126 y=660  293x36
lead       x=126  y=558  393x98
backing    x=126  y=512  207x42
```

- 封面 64×64；所有气泡左边缘 x=126 = 48+64+14（共同边对齐）；
- 第一个主唱底边 706+98=804 = 封面底边 740+64=804（底边对齐）；
- 组间间隔 10pt、组内间隔 4pt，与布局常量一致；换行不改变封面尺寸；
- 窗口层级 3（floating）、alpha=1；退出进程后窗口数归零。

完整链路 `amlyric pipeline`（假源 + 真实缓存读取/解析/布局）产生 2 个主唱气泡 + 封面：

```
cover  x=48  y=740  64x64
lead   x=126 y=706  334x98
lead   x=126 y=598  393x98
```

## 5. release `.app` 端到端

`./Scripts/make-app.sh release` 生成 `dist/Amlyric.app`（`Info.plist` 通过 `plutil -lint`，ad-hoc 签名）。用 release 二进制跑一次**真实链路**：真实「音乐」状态/位置/封面 + 一个临时缓存目录里的官方响应形状（歌词时间轴覆盖整首，避免器乐间隙），`AMLYRIC_CACHE_DIR` 指向该临时目录，不改动客户端缓存：

```
cover  x=48  y=740  64x64
lead   x=126 y=740  249x64
lead   x=126 y=666  200x64
```

`status` 同时报告 `phase=ready`、`quality=word`、`lines=2`、`timed_units=2`、`lyric_match=verifiedMetadata`、`artwork=true`；配置保持默认 `[48,216]`；kill 后进程退出且窗口数归零。

期间发现并修复了三个真实缺陷：

- `NSApplication.delegate` 是 weak，重构 CLI 时曾把 delegate 写成临时对象，导致 `applicationDidFinishLaunching` 不触发（编译器警告捕获）；改为持有强引用直到 run loop 结束。
- 拖动事件循环用 `.distantFuture` 无限等待，丢失 mouse-up 会让 `dragging` 永久为 true（配置不写、锚点漂到屏外）；改为 30 秒上限并保证 `onDragEnd` 一定送达。
- 配置每 0.5 秒无条件写盘；改为只在锚点实际变化时写，并增加单实例保护（第二次启动 `.app` 直接提示退出，避免双层气泡互相覆盖配置）。
- **封面上下颠倒**：flipped `NSView` 里调用 `NSImage.draw(in:from:operation:fraction:)` 会忽略上下文的 flipped 状态，把图像画反。离屏渲染红/蓝双色图定标后确认：baseline 得到「上蓝下红」，`respectFlipped: true` 与显式 CG 翻转都得到「上红下蓝」。生产绘制抽成 `CoverRenderer.draw`，改用 `respectFlipped: true`。顺带核查了 `Palette` 的缩略图取色：`CGBitmapContext` 第一行本来就是图像顶行，那里**不应**加 CG 翻转（一度误加，被新增的象限顺序断言抓到并撤回）。
- **背景网格糊成一片**：原先每个气泡各叠 4 个大半径径向渐变，并把已压暗的封面色再乘 3，得到刺眼的青→棕线性色带。改为移植 Windows 的 `background.rs` 公式：四个旋转各向异性高斯**加权平均**（不是相加）、坐标正弦 warp、钳制到 `[0.035, 0.30]` 暗带、一张 1200×1000 场由所有气泡按 UV 共享（`MeshRenderer`）。`Palette` 的色度保留从 0.85 微调到 1.10，避免低饱和封面下网格几乎不可辨。新增断言：网格像素全部 ≤0.31 亮度且有变化、共享场以封面锚点为中心、网格在 flipped 视图里正立。
- **文字 baseline 偏下**：`minimumLineHeight/maximumLineHeight = 字号×1.4` 的固定行框把多余空白塞在字形下方。离屏像素测量墨迹中心：固定行框 +4.2pt，去掉固定行高改自然行高 + 0.18× 行距后 +0.8pt。生产绘制抽成 `TextRenderer.draw`，新增「墨迹中心落在气泡中心 ±2pt」断言。
- **拖动卡顿、只在松手时跳一下**：`mouseDown` 里用 `window.nextEvent(matching: .leftMouseDragged/.leftMouseUp, inMode: .eventTracking)` 做阻塞式跟踪循环，主 run loop 被独占，default 模式的 60fps Timer 完全不触发，窗口只在 mouseUp 后一次性重排。改为标准 `mouseDragged`/`mouseUp` 覆写；每个 drag 事件直接 `WindowPool.translate` 平移窗口（`display: false`，不重绘网格/文字），拖动期间跳过重排，松手后强制一次完整重绘；Timer 改挂 `.common`。用 `AMLYRIC_TEST_DRAG=60,20` 内部钩子验证（系统级合成鼠标事件需要辅助功能权限，本机 `AXIsProcessTrusted=false`）：三个窗口 frame 同步从 `[(48,152) (126,252) (126,152)]` 变为 `[(108,172) (186,272) (186,172)]`，即逐事件 +60/+20。
- **Dock 里找不到程序**：原来照搬 Windows「不占任务栏」做成 `.accessory` + `LSUIElement=true`。默认改为 `.regular` 并在运行时设置 Dock 图标；验证 `NSRunningApplication.activationPolicy == 0 (regular)`，`--background` 仍为 `1 (accessory)`，第二次启动被单实例保护拦住。曾发现一个 22:47 启动的旧 `accessory` 实例一直在前台显示旧画面，已清理；旧实例不重启看不到任何修复。

`amlyric display` 可打印屏幕列表、全局锚点、选中屏幕与局部锚点，用于排查多屏坐标。`amlyric render [路径]` 用真实的 `BubbleView` 离屏渲染一张封面+气泡预览（并导出共享网格纹理 `-mesh.png`），`AMLYRIC_RENDER_LIVE_COVER=1` 时改用「音乐」当前封面配色；不需要屏幕录制授权。已用它目视确认：封面正立、文字垂直居中、背景为暗色细腻渐变而非色带。

## 6. 未在此环境验证

- `screencapture` 返回 `could not create image from display`（无屏幕录制授权），因此没有像素级截图/淡出 alpha 采样；窗口几何、层级与 `alphaValue` 通过 Quartz 窗口列表验证，颜色与文字绘制未做人眼验收。文字排版本身有 `AppKitTextMeasurer` / 逐字着色的断言覆盖。
- 完整 Xcode 下的 `swift test`、`.app` 双击后的自动化授权弹窗、全屏应用与多显示器拖动、长期运行稳定性、可听同步精度。
- 真实鼠标事件链的跟手程度：本机无辅助功能权限，无法合成 HID 事件；拖拽逻辑用 `AMLYRIC_TEST_DRAG` 钩子验证，`mouseDragged`/`mouseUp` 走 AppKit 标准 pressed-mouse tracking，未做人眼拖动验收。

这些与 Windows 版验证记录里的边界一致；短时检查不等于长期稳定性或可听同步验收。
