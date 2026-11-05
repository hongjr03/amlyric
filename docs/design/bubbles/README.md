# 气泡歌词：动效研究

这是可交互的设计原型与 Windows 窗口机制调查。正式 Rust 悬浮窗没有切换到气泡界面。

打开 [index.html](index.html)，无需构建、联网或安装前端依赖。字体使用仓库内的 IBM Plex，封面和全部句子都是合成素材，不读取播放内容。浏览器里的播放、暂停、时间轴仅控制这段 15 秒演示。

## 怎么看

页面初始停在主唱和翻译出现后。点击播放看完整进出过程；点击六个时刻或拖动时间轴检查细节。四个位置按钮切换左上、右上、左下、右下；拖动封面或气泡可移动整组。提供翻译开关、0.5×/1×/1.5×速度与减少动态选项。锚点不因歌词变化而切换，拖动结束才重新判断方向。

| 时刻 | 内容 |
|---|---|
| 0.70–3.00 秒 | 主唱与已有翻译一起出现 |
| 3.00 秒 | 伴唱从较小的独立气泡加入 |
| 5.20–6.70 秒 | 三条主唱、三条翻译和一条伴唱同时存在 |
| 9.00–10.10 秒 | 主唱已结束，仅伴唱继续 |
| 10.60–13.80 秒 | 长句换行，主唱保持 29 px |
| 13.80 秒后 | 结束即退场，不保留历史 |

桌面背景与下方控件是研究工具，正式产品不需要增加这些按钮、说明或播放操作。

## 此版采用的规则

1. 封面是稳定锚点。上角向下生长、下角向上生长；左角在封面右侧展开、右角在封面左侧展开。新的主唱组靠近锚点，已有组连续让位。各 agent 的原文继续靠左/右，歌词不水平居中。
2. 原文和已有翻译是一个稳定组，翻译作为较小的附属气泡，从组进入时一起布局。主唱 29 px，伴唱 18 px，翻译 14 px；不因其他声部进入而缩字、改宽度、重新换行。长句允许自然换行，无横向滚动。
3. 伴唱是附属声部，与所属主唱共用同一条横向对齐边，不缩进，也不额外收窄可用宽度；用较小字号、较淡颜色区分，生命周期独立。父主唱结束时，仍在唱的伴唱继续保留。三位主唱都可以独立保留；新出现的声音不把仍在唱的声音降为历史。
4. 开始时从封面方向短距离进入并显现。结束时立即开始 180 ms 淡出，无历史停留；待淡出结束再释放占位，其余组平滑收拢。连续播放检查曾发现“边淡出边回收占位”会使伴唱穿过主唱，已改为上述顺序。
5. 暂停冻结演示时间、高亮与背景变化，已发生的位移动作可以收敛到目标位置。拖时间轴直接重建该时间的状态，避免沿途补播大量过期入场动画。减少动态时立即定位，关闭装饰运动与进出过渡。
6. 所有气泡使用同一组封面色、同一个时间驱动的缓慢背景运动。原型没有音频分析；正式版可继续接已有频段能量。

原型的文字填充按合成句子时长分配，仅用于展示同时演唱的视觉状态。正式版仍必须使用真实 TTML 音节；行级数据不生成假逐字时间。

## 预览

- [左下，三句主唱＋伴唱＋翻译](preview-bl.png)
- [左上，同一时刻](preview-tl.png)
- [右下](preview-br.png) / [右上](preview-tr.png)
- [窄屏布局](preview-mobile.png)

静态图用于检查空间关系，进出规则请在页面内播放观察。生成了截图并做了几何检查，尚不能替代人的视觉验收。

## Windows 调查与独立实验

建议后续实现使用**一个透明、非激活的承载窗口，加封面和各气泡轮廓的联合原生区域**。所有气泡在同一画布中移动，拖动封面或任何气泡都移动同一个 HWND。承载画布可以超过旧的固定歌词矩形；封面在屏幕中的位置保持稳定，气泡往工作区内部展开。

调查依据：

- [Layered windows / hit testing](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)：分层窗口的形状与透明度参与命中测试；alpha 为零的区域允许鼠标通过。`WS_EX_TRANSPARENT` 对分层窗口会把整个窗口的鼠标输入交给下方，因此不能直接把整窗设为穿透再期待气泡可拖。
- [WM_NCHITTEST](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-nchittest)：`HTTRANSPARENT` 的文档保证限于同线程窗口，不应据此声称可以穿透到任意桌面应用。
- [SetWindowRgn](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowrgn)：区域以窗口左上角为坐标原点；成功后区域句柄归 Windows 所有。现有 Rust 窗口已用单个圆角 region，后续可扩展为多个轮廓的并集。
- [SetWindowPos](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos)：使用 `SWP_NOACTIVATE` 移动/调整承载窗口，保留现有 no-activate 行为。
- [MONITORINFO / rcWork](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfo)：按当前显示器工作区确定展开方向，排除任务栏；坐标可为负，需要结合每屏 DPI 转换。

[独立实验结果](windows-region-check.json)使用两个进程：底板窗口和封面＋两枚气泡的测试窗口。覆盖了以下真实桌面行为：

- 封面、气泡命中上层窗口；气泡之间和透明角落命中另一个进程的底板。
- 真实鼠标点击空白到达底板，点击气泡到达上层。
- 整组平移 `[72,-24]` 物理像素后命中关系保持正确。
- 移除一枚气泡的原生区域后，其原位置立即命中底板，另一枚气泡仍可命中。
- 前台焦点没有变化；恢复鼠标，关闭临时窗口，不发送播放控制。

这证明的是联合区域、跨进程输入与移动机制。正式 egui/Glow 画面、逐帧区域更新的成本、混合 DPI 和跨屏拖动仍需在后续实现时集成验证。浏览器自身的 `pointer-events` 不作为桌面穿透证据。

## 验证与复现

浏览器检查见 [browser-check.json](browser-check.json)：四角 × 六个时刻共 24 个几何案例无越界或重叠；伴唱/其他主唱进入前后，原主唱的宽、高和 29 px 字号相同；翻译开关、减少动态、进度与窄屏通过。

四角各连续播放 14.4 秒、约 866 帧。每帧检查两枚不透明度均大于 0.5 的组，未发现矩形相交。最大可见纵向单帧位移约 32.7 px。这是限定场景的几何采样，不保证所有任意歌词组合或所有低不透明度边缘完全不重叠，也不等于审美验收。

前端检查工具只需作为临时开发依赖安装，不更改 Rust 项目：

```powershell
npm install --prefix "$env:TEMP/amlyric-design-tools" --no-audit --no-fund playwright-core
node docs/design/bubbles/check.cjs
node docs/design/bubbles/motion.cjs bl
node docs/design/bubbles/motion.cjs tl
node docs/design/bubbles/motion.cjs br
node docs/design/bubbles/motion.cjs tr
python tests/desktop/bubble_region.py
```

浏览器检查默认使用已安装的 Microsoft Edge；`AMLYRIC_PLAYWRIGHT` 可指定其他 playwright-core 模块位置。最后一个命令会短暂使用真实鼠标和两个测试窗口，适合显式运行。
