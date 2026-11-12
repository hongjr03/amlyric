# 可视化骨架

背景不是一组手调常数，而是"**节拍锁定的慢变化**"：所有运动都由一个 tempo 相位驱动，另加几个按包络跟随的幅度量。这是 VJ / 节拍同步可视化软件（Resolume、TouchDesigner 一类）的通用结构，也是这类效果"看起来跟得上音乐且不抖"的原因。

## 数据流

```
crates/audio  ──PCM──▶  crates/core::spectrum::Analyzer ──Analysis──▶  background::Background ──Look──▶  渲染
（进程回环）            mid/side FFT + 谱通量 + chroma              包络跟随 + 节拍时钟                 CPU mesh / WGSL
                              │                                          │
                              └──▶ crate::beat::Tempo（自相关 + PLL）◀───┘
```

- **`Analysis`**（每 21.3 ms 一帧）：三段 RMS、三段 side、谱通量、谱质心、chroma 变化、`Beat { period, phase, confidence }`、帧计数。
- **`Audio`**：给平台用的 13 个 float 打包形式（`AUDIO_FLOATS`），C ABI 与 Swift 共用同一份布局。
- **`Look`**：渲染契约。CPU mesh（macOS / Windows 回退）和 WGSL pass 读同一份值，就像 `MeshRenderer.textureRect` 与 `sample_window` 互为镜像。

## 每个参数从哪来

| `Look` 字段 | 被什么驱动 | 看到的效果 | 出处 |
|---|---|---|---|
| `zoom[2]` | beat 包络、swell、低频、电平 | 气泡随拍轻微呼吸；正拍缩放最大 | 包络跟随 + 节拍相位 |
| `drift[2]` | 轨道相位（每 32 拍一圈）、宽度、电平 | 缓慢平移，一个乐句量级的位移 | 节拍相位 |
| `spin` | 轨道相位的 0.35 倍 | 色团构图极慢地转 | 节拍相位 |
| `warp` | 高频、beat | 局部形变 | 域扭曲（domain warp） |
| `scale` | 谱质心、高频 → 26–42 特征/场 | 4–8 texel 的柔和纹理（≈40–75 屏幕像素） | 值噪声（value noise） |
| `detail` | 高频、beat | 颗粒的量，最大约 ±18% | 同上 |
| `beat` | `exp(-phase/0.28)` × 置信度 | 正拍的一下 | PLL 相位 |
| `swell` | `0.5-0.5cos(2π·phase)` | 一拍一个来回的平滑呼吸 | PLL 相位 |
| `hue` | 每小节累积的 chroma 变化 | 转调 / 新声部进入时换一次配色 | chroma 余弦距离 |
| `bright` | 谱质心 | 冷暖倾斜 | 对数频率质心 |
| `glow` | beat（系数 0.16） | 正拍整体提亮（不位移也能看见） | PLL 相位 |

## 算法出处

| 环节 | 算法 | 参考 |
|---|---|---|
| 分频能量 | mid/side 变换 + Hann 窗 FFT，`mid²+side²` 等于原声道功率 | Parseval；立体声宽度 = side/rms |
| onset 包络 | 半波整流谱通量，按总幅度归一化 | Böck & Widmer, *Maximum filter vibrato suppression for onset detection* (2013) |
| 测速 | onset 包络自相关 + 对数高斯先验（中心 120 BPM，σ=1 八度） | Ellis, *Beat Tracking by Dynamic Programming* (2007)；`librosa.beat.tempo` |
| 相位 | 强 onset 把相位拉回网格（PLL），换速时保持相位连续 | 节拍同步可视化的通用做法 |
| 音色 | 对数频率谱质心 | 通用 MIR 特征 |
| 和声变化 | 平滑谱折叠的 12 维 chroma，与 0.5 s 前作余弦距离 | Müller, *Fundamentals of Music Processing* |

## 只有这几个旋钮

```
ATTACK / RELEASE   包络跟随的快慢（12 / 2.5 每秒）  —— 决定"多跟手"
BEAT_DECAY         正拍包络的衰减（0.28 拍）        —— 决定"一下有多长"
ORBIT_BEATS        轨道周期（32 拍）                —— 决定缓慢平移有多慢
scale 公式         26 + 10·质心 + 6·高频            —— 决定纹理多细（越大越密，见下）
detail 公式        0.07 + 0.05·高频 + 0.06·beat    —— 决定纹理对比度
glow               0.16 · beat                      —— 决定"提亮"有多明显
```

### 纹理为什么不能更细

CPU 网格只有 **128 texel 宽**，而一个 200 px 的气泡只采样其中约 **21 texel**（纵向 6.8 个）。所以：

- 特征 4–8 texel = 40–75 屏幕像素 → 柔软、像光斑；
- 特征 1–2 texel → 每个 texel 都在跳变，线性放大后就是**满屏细密颗粒**，也就是"密集恐惧"那种观感。

上一版把 `scale` 调到 55–110（每特征 1.2–2.3 texel）并配 ±45% 对比度，正好落在这个坏区间。现在 `scale` 26–42、`detail` ≤ ±18%，并把噪声在横向上拉伸 1.7 倍，读起来是缓慢的流而不是点。

两条测试锁住这件事：`the_grain_stays_soft_instead_of_speckled`（气泡窗口内相邻 texel 硬跳变比例 < 25%，且颗粒幅度在 0.3–3/255 之间），`the_beat_is_still_visible_after_softening`（正拍前后气泡平均亮度差 > 8%）。

没有任何一层使用固定周期的弹簧或震荡器：快的成分只存在于节拍相位的整数倍上，所以"越加越抖"这条路在结构上被堵住了。

## 已验证的幅度

用合成的 120 BPM 流（固定乐队、固定音色）测一个 200×64 气泡切片：

- 正拍到正拍之间，气泡切片平均亮度 57.4 → 70.3（**约 22%** 起伏）；
- 相对正拍帧的逐像素平均差峰值 **7.3/255**；
- 缩放 1.17 → 1.33，纹理随之缩放 12%；
- 颗粒在气泡内的相邻 texel 平均差 ~1.5/255（软），硬跳变比例 < 25%。

回归测试锁住了这些性质：`the_beat_envelope_peaks_on_the_grid_not_in_between`（脉冲在网格上）、`one_dominant_period_bounds_every_fast_layer`（zoom < 1.5、drift < 0.10）、`a_harmony_change_only_recolours_on_a_bar_line`（配色只在小节线变）、`a_click_track_locks_the_beat_end_to_end`（样本 → BPM 全链路）。

## 渲染：两条路径，一份参数

| 平台 | 渲染 | 分辨率 | 状态 |
|---|---|---|---|
| Windows | `src/overlay/render.rs` + `wash.wgsl`：一次全屏 pass 把场画进 512×427 的离屏纹理，egui 按气泡的 UV 窗口采样它 | 512×427 | 已接入 |
| macOS / 无 GPU | `core::background::mesh` 直接出字节，上传成 egui 纹理 | 128×107 | 保留 |

两者读的是同一份共享核心数据：`Look`、`placement()`（四个色团的中心/扩散/旋转）、`shaded_palette()`（暗带裁切 + 调色板轮换）。所以两边不会各自长歪——和 `MeshRenderer.textureRect ↔ sample_window` 是同一个约定。

GPU 路径的意义就是上面那条"128 texel 上限"：同样的 40–75 屏幕像素特征，在 512 texel 宽的场里有 4 倍 texel 可用，第三层倍频也不会变成颗粒。参数和配方完全不变，只是画得更细。

**验证**：纹理带 `COPY_SRC`，`the_gpu_field_matches_the_cpu_field_and_stays_in_the_band` 把 GPU 输出读回来和 CPU 输出对比——均值差 < 12/255、每个通道都在 8–77 的可读带内、相邻 texel 平均跳变 < 3/255、正拍提亮 > 5%、换调色板会变。没有可用适配器时测试会打印跳过而不是失败。`visual_fixture` 的 JSON 里 `gpu_field: true` 确认窗口真的走的是 GPU 路径。

**没有做**：`512×2` 频谱纹理（Shadertoy 约定）还没接。理由是现在所有运动参数都在 `Look` 里，上传一张没人读的纹理属于形式主义；等真的做"可切换预设、每个预设自己读频谱"时再加，那时它才有意义。

