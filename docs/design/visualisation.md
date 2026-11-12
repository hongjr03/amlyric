# 可视化骨架

背景不是一组手调常数，而是"**一个快层 + 几个慢层**"：音乐的事件只通过一条包络影响画面（打击感），其余全部是随音乐自身变化的慢量。没有任何一层在预测节拍——实测从样本到提亮过半只要 17 ms，比任何测速器都稳。

## 数据流

```
crates/audio  ──PCM──▶  crates/core::spectrum::Analyzer ──Analysis──▶  background::Background ──Look──▶  渲染
（进程回环）            mid/side FFT + 谱通量 + chroma              包络跟随 + 打击归一化               CPU mesh / WGSL
```

- **`Analysis`**（每 21.3 ms 一帧）：三段 RMS、三段 side、谱通量、谱质心、chroma 变化。
- **`Audio`**：给平台用的 9 个 float 打包形式（`AUDIO_FLOATS`），C ABI 与 Swift 共用同一份布局。
- **`Look`**：渲染契约。CPU mesh（macOS / Windows 回退）和 WGSL pass 读同一份值，就像 `MeshRenderer.textureRect` 与 `sample_window` 互为镜像。

## 每个参数从哪来

| `Look` 字段 | 被什么驱动 | 看到的效果 | 出处 |
|---|---|---|---|
| `zoom[2]` | hit、低频、电平 | 打击时轻微放大，其余时候呼吸 | 包络跟随 |
| `drift[2]` | 轨道相位（每 24 s 一圈）、宽度、电平 | 缓慢平移，一个乐句量级的位移 | 时间积分 |
| `spin` | 轨道相位的 0.35 倍 | 色团构图极慢地转 | 时间积分 |
| `warp` | 高频、hit | 局部形变 | 域扭曲（domain warp） |
| `scale` | 谱质心、高频 → 26–42 特征/场 | 4–8 texel 的柔和纹理（≈40–75 屏幕像素） | 值噪声（value noise） |
| `detail` | 高频、hit | 颗粒的量，最大约 ±20% | 同上 |
| `hit` | 谱通量 / 最近 3 s 最强通量，攻击 120/s、释放 9/s | 鼓点的一下（起得快、落得慢） | 包络跟随 + AGC |
| `hue` | chroma novelty 的时间积分 | 转调 / 新声部进入时缓慢换配色 | chroma 余弦距离 |
| `bright` | 谱质心 | 冷暖倾斜 | 对数频率质心 |
| `glow` | hit（系数 0.16） | 打击时整体提亮（不位移也能看见） | 包络跟随 |

## 算法出处

| 环节 | 算法 | 参考 |
|---|---|---|
| 分频能量 | mid/side 变换 + Hann 窗 FFT，`mid²+side²` 等于原声道功率 | Parseval；立体声宽度 = side/rms |
| onset 包络 | 半波整流谱通量，按总幅度归一化 | Böck & Widmer, *Maximum filter vibrato suppression for onset detection* (2013) |
| 打击归一化 | 通量 ÷ 最近 3 s 的最强通量（peak 以 3 s 时间常数衰减） | 可视化的 AGC 惯例；避免安静段落看不见、响亮段落钉满 |
| 音色 | 对数频率谱质心 | 通用 MIR 特征 |
| 和声变化 | 平滑谱折叠的 12 维 chroma，与 0.5 s 前作余弦距离 | Müller, *Fundamentals of Music Processing* |

## 只有这几个旋钮

```
HIT_ATTACK / HIT_RELEASE   120 / 9 每秒    —— 决定"一下有多快、多长"
HIT_FLOOR                  0.03            —— 低于它的通量不算事件（静音不打）
ATTACK / RELEASE           12 / 2.5 每秒   —— 慢层（能量、宽度）的跟随速度
ORBIT_SECONDS              24 s            —— 缓慢平移一圈的时间
scale 公式  26 + 10·质心 + 6·高频          —— 纹理多细（越大越密，见下）
detail 公式  0.07 + 0.05·高频 + 0.08·hit   —— 纹理对比度
glow        0.16 · hit                     —— "提亮"有多明显
```

### 纹理为什么不能更细

CPU 网格只有 **128 texel 宽**，而一个 200 px 的气泡只采样其中约 **21 texel**（纵向 6.8 个）。所以：

- 特征 4–8 texel = 40–75 屏幕像素 → 柔软、像光斑；
- 特征 1–2 texel → 每个 texel 都在跳变，线性放大后就是**满屏细密颗粒**，也就是"密集恐惧"那种观感。

上一版把 `scale` 调到 55–110（每特征 1.2–2.3 texel）并配 ±45% 对比度，正好落在这个坏区间。现在 `scale` 26–42、`detail` ≤ ±18%，并把噪声在横向上拉伸 1.7 倍，读起来是缓慢的流而不是点。

两条测试锁住这件事：`the_grain_stays_soft_instead_of_speckled`（气泡窗口内相邻 texel 硬跳变比例 < 25%，且颗粒幅度在 0.3–3/255 之间），`the_punch_lifts_the_bubble_even_though_the_grain_is_soft`（打击帧比静止帧平均亮度高 > 8%）。

没有任何一层使用固定周期的弹簧或震荡器：唯一的快层是 `hit`，它由 onset 包络驱动、有明确的上界（0…1）并且会衰减到 0，所以"越加越抖"这条路在结构上被堵住了。

## 已验证的打击形状

把一个 5 ms 的 click 从样本一路送进画面（`Analyzer` → `Background`，按 60 fps 驱动）：

| 时刻 | hit | glow |
|---|---|---|
| 0 ms | 0.00 | 0.000 |
| +17 ms | 0.85 | 0.137 |
| +33 ms | 0.98 | 0.157（峰值） |
| +100 ms | 0.59 | 0.095 |
| +200 ms | 0.25 | 0.040 |
| +317 ms | — | < 10% 峰值 |

即**样本到提亮过半 17 ms**，整下打击约 0.3 s 落回。气泡切片在打击帧比静止帧平均亮度高约 22%（`the_punch_lifts_the_bubble_even_though_the_grain_is_soft`），颗粒仍是软的（相邻 texel 平均差 ~1.5/255，硬跳变 < 25%）。

回归测试锁住这些性质：`a_hit_rises_in_about_forty_ms_and_falls_in_about_a_quarter_second`（起落时间）、`a_click_reaches_the_glow_in_under_sixty_ms`（全链路延迟）、`the_hit_is_relative_to_the_loudest_recent_onset`（AGC）、`silence_never_punches`、`the_hit_is_the_only_fast_layer_and_it_is_bounded`（zoom < 1.6、drift < 0.10）。

## 渲染：两条路径，一份参数

| 平台 | 渲染 | 分辨率 | 状态 |
|---|---|---|---|
| Windows | `src/overlay/render.rs` + `wash.wgsl`：一次全屏 pass 把场画进 512×427 的离屏纹理，egui 按气泡的 UV 窗口采样它 | 512×427 | 已接入 |
| macOS / 无 GPU | `core::background::mesh` 直接出字节，上传成 egui 纹理 | 128×107 | 保留 |

两者读的是同一份共享核心数据：`Look`、`placement()`（四个色团的中心/扩散/旋转）、`shaded_palette()`（暗带裁切 + 调色板轮换）。所以两边不会各自长歪——和 `MeshRenderer.textureRect ↔ sample_window` 是同一个约定。

GPU 路径的意义就是上面那条"128 texel 上限"：同样的 40–75 屏幕像素特征，在 512 texel 宽的场里有 4 倍 texel 可用，第三层倍频也不会变成颗粒。参数和配方完全不变，只是画得更细。

**验证**：纹理带 `COPY_SRC`，`the_gpu_field_matches_the_cpu_field_and_stays_in_the_band` 把 GPU 输出读回来和 CPU 输出对比——均值差 < 12/255、每个通道都在 8–77 的可读带内、相邻 texel 平均跳变 < 3/255、正拍提亮 > 5%、换调色板会变。没有可用适配器时测试会打印跳过而不是失败。`visual_fixture` 的 JSON 里 `gpu_field: true` 确认窗口真的走的是 GPU 路径。

**没有做**：`512×2` 频谱纹理（Shadertoy 约定）还没接。理由是现在所有运动参数都在 `Look` 里，上传一张没人读的纹理属于形式主义；等真的做"可切换预设、每个预设自己读频谱"时再加，那时它才有意义。

**为什么没有节拍锁定**：试过一版自相关测速 + PLL 的方案（还在 git 历史里）。它的好处是锁对时打击与网格零延迟，代价是一旦估错（倍/半速、段落切换、前 4 s 没锁上）就整段打错拍，而"打错拍"比"晚 17 ms"难看得多。现在的打击由 onset 包络直接驱动，不预测、不对网格。

