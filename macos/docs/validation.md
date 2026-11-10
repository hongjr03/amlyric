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

## 6. 第二轮：本地文件歌词、背景、文字裁剪、拖动

四份反馈各自查到不同的真实原因，逐条记录证据：

- **本地 `.m4p` 加载不到歌词**：用真实文件核对，`F098…03 (......催眠大师)….m4p` 的 `cnID` 是 `1646586423`，而客户端为同一首歌缓存的 `syllable-lyrics` 资产 id 是 `1684468961`（Apple 请求带 `filter[equivalents]`），精确 ID 必然不命中；兜底的四字段校验又失败，因为缓存里的 `albumName` 是 `马拉美的星期二 (Deluxe Edition)`，而「音乐」对本地文件的 `album` 是 `马拉美的星期二`（同一首歌 `duration` 164.232 s 对 164233 ms，`track number` 3 对 3）。改为：比较前 NFC 规范化、允许专辑名一侧带 Apple 版本后缀、多版本用 `track number` 破平局且仍要求唯一。新增 `cacheAlbumEdition`（含双向后缀、同专辑不同 track number、NFC 分解重音、不同专辑仍为 miss）。
- **背景与 Windows 不一致**：Windows 的 `paint_surface` 是"封面模糊纹理 + 45% 四色网格"，并按 `flow.view()` 的 zoom/drift 采样；macOS 之前只画网格、且忽略 zoom/drift，所以只有一团平滑渐变。新增 FFI `amlyric_background_view`（4 字节浮点数组）与 `amlyric_artwork_field`（与 Windows 同一份 `artwork_field` 实现），Swift 侧 `CoverImage.decode` 生成 160×128 场，`MeshRenderer.paint` 两层叠加并用同一个采样窗口。离屏 `render` 的前后像素对比：气泡底色由 `62/58/65` 变为 `58/49/61`（封面的紫绿进入了气泡），FFI 单测断言场保留封面左右结构、全部像素在暗带内、zoom 始终 > 1。
- **文字在气泡里抖动 / 三行字第三行不显示**：两个都是"量出来的行数和画出来的行数不一致"这一条病根。旧代码用 `bounds.insetBy(dx:y: VERTICAL)` 的方框绘制（比文字自然行高更矮），并且**按窗口宽度**重新排版，而共享 core 是按 `max_width` 测量和定框的；于是重排后多出的一行落在框外被裁掉。改为：绘制宽度用 core 传下来的 `max_width`，行数/宽度测量与绘制都走 CoreText 同一引擎，整块在无界路径里排完再按实际字块高度居中（`mirror` 计算），右对齐按最宽行对齐。新增断言：三行歌词三行都可见（按墨迹带计数）、5 组中英混排样本的"测量行数 = 绘制行数"、以及"入场动画结束后 40 帧内几何完全不动"（先证伪过一次：第 0 帧取样时入场动画未结束，x 会移动 0.54pt，说明气泡入场本身是滑入而非抖动）。
- **拖动**：改为绝对锚点（`Drag.anchor`，按下时的 anchor + 光标位移），丢事件/合帧都不会累积偏差；`acceptsFirstMouse` 让非激活窗口的第一次按下也立即生效；tick 每帧轮询 `NSPressedMouseButtons` 兜底丢失的 mouse-up（对齐 Windows 的 `primary_down()`）；拖动期间不再冻结内容，宽度冻结（对齐 Windows 的 `Plan::width`）。单实例从"仅 `.app` 按 bundle id 判定"改为 `instance.lock` 文件锁——否则 `.app` 和终端裸二进制可以同时开两层气泡，屏幕上就是"同一句话两份、错开几像素"，与反馈的"字在气泡里抖"完全同形。

改完背景之后用 `AMLYRIC_DUMP_PNG` 把**气泡自己画出来的位图**导出，才把"文字两份、错开几像素"和"气泡发白透明"两件事定位清楚（截屏会被窗口合成、桌面背景和别的窗口干扰，前两轮曾一度把桌面照片当成气泡背景）：

- **背景纹理整块跑出气泡**：`MeshRenderer.paint` 拿到的是**屏幕局部坐标**里的 `surface.rect`／`field`，但绘制发生在**视图自己的 (0,0)** 里；没有把两者按气泡原点 rebase，纹理矩形就落在视图外面，只剩 36% 的声部色调铺满气泡——屏幕上看起来就是"气泡半透明、后面的窗口文字透上来"。修好后同一处像素从"只有色调"变成"纹理 + 色调"。
- **亮色副本偏到一边**：右对齐（气泡在屏幕右侧）时行要在"最宽行"内对齐，裁剪层用了 `shift`，暗色层没用——两份文字差了几像素。修法是把同一个 `shift` 也应用到暗色层。新增断言：整行已唱时，亮色副本的墨迹框必须和未唱时的墨迹框完全重合（上、下、左、右各 0.5pt），去掉修复即失败（15.0 ≠ 22.0）。
- **脏矩形残留**：AppKit 会把视图绘制裁到 dirty rect，而气泡每次都要重画整块（背景＋纹理＋文字）。`BubbleView.draw` 里先 `resetClip()` 再按圆角路径裁剪；另外 `TextRenderer` 每次进入文本空间都会重置 `textMatrix` 与 `textPosition`（CoreText 的笔位不属于保存的图形状态，图层复用的上下文会带着上一帧的笔位）。
- **行数与绘制不一致**：`AppKitTextMeasurer` 的行数改由 CoreText `CTFramesetter`（与渲染同一引擎）给出，绘制宽度用 core 传下来的 `max_width` 而不是窗口宽度，整块在无界路径里排完再按实际字块高度居中——三行歌词的第三行不再被裁掉。

`./.build/release/amlyric selftest` 从 16 项增加到 27 项，全部通过（新增：三行全显示、测量与绘制行数一致、右对齐短行对齐、亮色副本与文字重合、陈旧笔位不移动裁剪、气泡在色调下仍不透明、采样场覆盖整个气泡、入场结束后 40 帧几何不动、拖动锚点绝对换算、两种歌词行同时在场时不共用窗口槽位）；`cargo test -p amlyric-core -p amlyric-ffi` 45 + 2 项通过，`cargo fmt --all --check` 干净。`amlyric render` 目视确认亮/暗分界是硬边（不是逐字渐变），墨迹中心 99（气泡中心 100，2× 位图），裁剪区恰好停在已唱前缀末尾；`AMLYRIC_DUMP_PNG` 导出的真实气泡位图确认背景纹理、双层文字与右对齐都正确。

## 7. 第三轮：进程音频 tap，删掉歌词活动 fallback

用户反馈“渐变动效跟音频关系不大”。实测确认不是错觉：macOS 版此前完全不接音频，唯一的音乐信号是 `Plan::activity`，而它在 core 里是**按歌词行阶跃**的（主唱一行 0.3、伴唱 0.12，行内恒定），flow 又只对变化有反应。用同一个 `Background` 以 60fps 跑 3 秒统计 64×24 mesh 的逐帧像素差：

| 输入 | 逐帧平均变化 | zoom 区间 |
| --- | --- | --- |
| level 恒 0.30（在唱一行） | 841 | 1.061–1.097 |
| level 每 250 ms 跳变 | 937 | 1.061–1.091 |
| level 恒 0.00（静音） | 818 | 1.060–1.080 |

静音与在唱只差 ~3%。于是：

- FFT 从 `crates/audio` 移到 `crates/core::spectrum`（`rustfft` 依赖随之上移），两端共用同一份 4096 点 Hann、1024 步进、三段 RMS 与 dBFS 映射；新增 `with_sample_rate`，因为 tap 的采样率不一定是 48 kHz（44.1 kHz 的频段边界单测）。
- FFI 暴露 `amlyric_spectrum_new_rate/push/rms/visual/clear`，ABI 测试用 750 Hz 正弦锁定“中频段有能量、两侧接近零、静音不归一化”。
- macOS 侧新增 `MusicAudioTap`：`kAudioHardwarePropertyProcessObjectList` 找「音乐」的音频进程对象 → `CATapDescription(stereoMixdownOfProcesses:)`（`muteBehavior = .unmuted`，不静音用户正在听的音频）→ `AudioHardwareCreateProcessTap` → 私有 aggregate device（tap + 默认输出设备提供时钟）→ `AudioDeviceCreateIOProcIDWithBlock`。HAL 回调只做一次拷贝（交错/分平面两种布局都处理，纯函数 `frames(from:channels:interleaved:)` 有单测），FFT 在主线程的 tick 里做。采样上限 1 秒，避免 tick 卡住时无界增长；「音乐」重启后 2 秒内重建 tap；从暂停到播放时重建一次（暂停期间 tap 不产生 IO 周期）。
- 删除 fallback：`Plan::activity`、`amlyric_plan_activity`、Swift 绑定与 Windows 的 `unwrap_or_else(activity)` 全部移除；`level` 只来自音频峰值。tap 不可用时菜单栏写明原因（`waiting_for_music` / `audio_permission_denied` / 具体错误码），不再假装有动效。
- `Info.plist` 增加 `NSAudioCaptureUsageDescription`（`plutil -lint` 通过）。

实测证据：`amlyric audio --seconds 3 --pid $(afplay tone.wav 的 pid)` 输出 `status=running`、`callbacks` 与 `frames` 随 IO 周期增长、`peak≈0.41–0.54`、三段 `0.86/0.78/0.72`（合成音同时含 90 Hz、750 Hz、6 kHz）；对不存在音频对象的进程返回 `no_audio_process`；`Music` 暂停时 tap 建立成功但无 IO 周期（回调数与帧数为 0，符合只有进程在渲染时才有数据）。自检 27 → 29 项（新增频段映射、tap 缓冲区两种布局），`cargo test -p amlyric-core -p amlyric-ffi` 48 + 2 通过。

## 8. 第四轮：让开全屏应用

用户希望打游戏时悬浮窗不要占屏幕中央。加了「全屏应用时自动隐藏」（默认开，菜单里可关）与「隐藏悬浮窗」（手动）：

- 判定：前台应用（排除自身与「音乐」）是否有 layer-0 窗口覆盖**整个屏幕 frame**（含菜单栏）。最大化的窗口停在 `visibleFrame`，因此不会误判；CoreGraphics 的 top-left 坐标只在 `FullScreen.cgRect` 里换算一次。前台变化每 0.5 秒复查一次。
- 隐藏时 `WindowPool.setHidden` 把气泡 `orderOut`、停止音频 tap、tick 只更新播放时钟后直接返回（不做排版/网格/FFT）；恢复时清空 `lastScene/lastSurfaces/lastMesh` 强制整块重绘。
- 菜单新增两项，菜单打开时刷新勾选状态；`Config` 增加可选的 `hideInFullScreen`（缺省 true，旧配置照常加载）。
- 自检 29 → 30 项：新增“全屏窗口与最大化窗口的区分”（含 1pt 四舍五入、30pt 菜单栏缺口、零尺寸窗口），以及旧配置缺字段时默认为开的断言。

实测：伪装成前台全屏应用无法在本机安全复现（会打断当前桌面），因此只验证了纯判定函数与菜单逻辑；实机“开游戏自动让开”需用户验收。

## 9. 第五轮：1pt 抖动与内边距实测

用户仍报告“气泡抖动”。加了 `AMLYRIC_TRACE`（每帧一行：窗口 frame、窗口内文字块原点、场景 rect、计划宽度），跑 12 秒后统计得到确证：

```
13:o  113: frame=(1001,719,383,64) …
      115: frame=( 995,719,384,64)
      118: frame=( 993,719,383,64)
      120: frame=( 992,719,384,64)
      …   x 在 991/992 之间、宽度在 383/384 之间逐帧来回
```

- 病因：共享 core 的位置是**缓动出来的小数**（`entry.position`），窗口每帧被 `setFrame` 设成带小数点的 frame；**AppKit 会把无边框窗口的四条边各自取整**，所以同一个目标在分数靠近 .5 时被取整成 991 或 992、宽度 383 或 384 —— 逐帧来回，就是肉眼看到的 1pt 抖动（同时也是文字发虚的原因：窗口落在小数偏移上会被合成器重采样）。
- 修法：新增 `PlacementSnap.rect`，在**送往窗口服务器之前**按整点吸附（原点、右边缘、下边缘各自取整）；吸附后目标与 `window.frame` 相等，`apply` 不再重复 `setFrame`，缓动的千分之几点漂移也不会产生第二个 frame。拖动同样吸附。
- 实测复验：同样 12 秒，6 个窗口的 A,B,A 交替次数 **0**，稳定段 x/宽度都是单一值。

内边距/行距：用 2 行 29pt 气泡（98pt 高）离屏量墨迹——上 14.5pt、下 15.0pt、行间 14.0pt、行起点间距 40.6pt（= 1.4em），水平内边距 14pt。对照设计原型 `docs/design/bubbles/prototype.css`（lead：`padding: 8px 14px`、`line-height: 1.38`、`min-height: 64px`；backing 1.45；translation 1.55）——行框与内边距与原型一致，差异来自字形在行框内的位置（PingFang 的内部行距）。也就是说“看起来更大的空白”是字体的墨迹盒，不是内边距常量；如果要更紧，只能动共享契约（1.4em → 更小）或渲染行高。

自检 30 → 31 项（新增“小数 frame 吸附到整点且亚点漂移不产生第二个 frame”）。

## 10. 未在此环境验证

- `screencapture` 返回 `could not create image from display`（无屏幕录制授权），因此没有像素级截图/淡出 alpha 采样；窗口几何、层级与 `alphaValue` 通过 Quartz 窗口列表验证，颜色与文字绘制未做人眼验收。文字排版本身有 `AppKitTextMeasurer` / 逐字着色的断言覆盖。
- 完整 Xcode 下的 `swift test`、`.app` 双击后的自动化授权弹窗、全屏应用与多显示器拖动、长期运行稳定性、可听同步精度。
- 真实鼠标事件链的跟手程度：本机无辅助功能权限，无法合成 HID 事件；拖动改为绝对锚点后只有 `Drag.anchor` 的数学断言与 `AMLYRIC_TEST_DRAG` 钩子，仍未做人眼拖动验收（本轮为避免和用户正在运行的实例互相干扰，也没有再跑合成拖动）。
- 进程 tap 的**真实播放**链路（「音乐」正在出声 → 频段跟着音乐变化）尚未由人眼/人耳验收：本轮只验证了合成音频经 `afplay` 的同一路径，以及暂停态的“无 IO 周期”；`amlyric audio` 可直接复验。
- tap 首次建立的「系统音频录制」授权弹窗未在本环境触发（CLI 已具备权限），`.app` 首次运行需要用户点一次允许。
- 与 Windows 的背景一致性只核到"同一份 `artwork_field`/`mesh`/`view` 输入 + 同样的两层叠加系数"，没有在同一张封面上做两平台逐像素比对（本环境没有 Windows 桌面）。
- 三行字的具体那首歌、以及"抖动"发生时是否同时开了两个实例，还需要用户确认；本轮把两条路径都堵了，但没有复现原始现象本身。

这些与 Windows 版验证记录里的边界一致；短时检查不等于长期稳定性或可听同步验收。
