# 封面网格渐变悬浮窗验证

本轮实现左侧封面、右侧当前歌词的紧凑布局；移除歌名/歌手/专辑、下一句、锁定状态及全局快捷键。普通高度 104 个逻辑像素，多人同时演唱时按内容增高。封面及网格颜色按原生 AdamId 获取，网格流动由公开应用音量峰值平滑驱动，暂停时冻结。未接入节拍识别或新的播放时钟。

## 截图

以下是实际 egui/Glow 窗口的截图，使用合成歌词与占位封面，不含用户当前歌词。生成时桌面缩放为 200%，此处缩至逻辑尺寸。每张对照图上方为浅色背景，下方为深色背景。

普通状态，960 × 104：

![普通歌词在浅色和深色背景上](mesh-normal-backgrounds.png)

长句、重叠双人主唱与伴唱，960 × 215：

![长句和多人歌词在浅色和深色背景上](mesh-duet-backgrounds.png)

原始透明图：[普通状态](mesh-normal.png)、[多人状态](mesh-duet.png)。截图已生成，未进行人工视觉验收。程序化检查确认外角透明、正文底色 alpha 为 250/255、明亮文字像素未触碰上下边缘。长句先完整排版，再使用最多两行的移动窗口；截图仅表示该时刻可见的部分。

## 实测与测试

结构化摘要见 [mesh-overlay.json](mesh-overlay.json)。

- Rust 常规测试 37 项、Python 12 项通过，严格 Clippy 通过。覆盖 UTF-8 高亮范围、换行、显式换行、人声 agent 继承、重叠主唱、段落/嵌套伴唱、伴唱独立时限及只有伴唱的段落。
- 当前原生歌曲 ID `1871085681` 的封面成功获取并解码至 128 × 128。原生 TTML 解析为 113 行、1 个 agent、7 个伴唱片段；该观察验证了真实伴唱数据的保留，未验证实际双人曲目的重叠演唱。
- Windows 公开会话音量表观察 3 秒：59 份有效样本均非零，相邻样本变化 34 次。只读取 Apple Music / AMPLibraryAgent 会话的数值峰值，不打开录音/loopback 流，不取得或保存 PCM。
- [正式 status](mesh-overlay-status.jsonl) 共 16 份样本，初始化后 13 份为 `native / ready`，113 行、572 个主唱 timed unit、Word 质量。该窗口内播放器暂停，位置保持 `270173ms`。音量表观察发生在另一时间窗口，不能据此宣称暂停时仍有音频。
- [窗口记录](mesh-overlay-window.json) 验证了正式悬浮窗的 layered、tool-window、no-activate 样式，窗口未持有前台焦点。第一轮 `WM_CLOSE` 正常退出码为 0；第二轮启动后保留运行。
- 实际检查发现窗口框架可能在显示/调整高度时重建扩展样式；已在每帧核对并按需恢复透明、tool-window、no-activate 标记。避免只在首帧设置而随后丢失。

复现需要桌面/网络的测试：

```powershell
cargo test --locked visual_fixture -- --ignored --nocapture
$env:AMLYRIC_UI_SCENE = 'duet'
cargo test --locked visual_fixture -- --ignored --nocapture
Remove-Item Env:AMLYRIC_UI_SCENE
cargo test --locked current_native_assets -- --ignored --nocapture
cargo test --locked live_meter -- --ignored --nocapture
```

`visual_fixture` 将截图写入临时目录 `amlyric-normal.png` / `amlyric-duet.png`，不写入位置配置、不读取真实歌词。其余两个测试只读当前原生数据、下载歌曲封面或观察音量数值，不发送播放控制。

本轮没有发送暂停、播放、seek 或切歌命令。未进行真实鼠标拖动的端到端验收、人工视觉验收、可听同步测量、真实双人歌曲重叠演唱验收或长时间稳定性验收。歌词时钟仍为客户端缓存位置的本地插值。
