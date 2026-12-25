# 设计规范（Design System）

`amlyric` 的圆角、间距与字号比例统一定义在 [`crates/core/src/design.rs`](../crates/core/src/design.rs)，通过 C ABI 同步至 macOS Swift（`Layout`），并在 Web 端由 [`web/src/render/design.ts`](../web/src/render/design.ts) 与 CSS 变量镜像。

## 圆角半径比例

参考 Apple HIG 连续圆角比例（短边的约 **22%**），结合三项约束确保不同尺寸元素在视觉上保持统一张力：

1. **气泡比例缩放（`surface_radius(width, height)`）**：
   \[
   r = \min\left(\operatorname{clamp}\left(\operatorname{round}(\min(w, h) \times 0.22),\ 6,\ 16\right),\ \frac{\min(w, h)}{2}\right)
   \]
2. **专辑封面次线性缩放（`artwork_radius(side)`）**：
   大尺寸封面避免过度“糖果化”，参考 Apple Music 封面曲线：
   \[
   r = \min\left(\operatorname{clamp}\left(\operatorname{round}\left(\min(s \times 0.22,\ 14 + \max(s - 64,\ 0) \times 0.065)\right),\ 6,\ 28\right),\ \frac{s}{2}\right)
   \]
3. **同心嵌套（`concentric_radius` / `inner_stroke_radius`）**：
   - 嵌套容器：`max(outer_radius - inset, 6)`
   - 1px 内描边：`max(outer_radius - 0.5, 1)`

### 常用尺寸对照表

| 元素 | 典型尺寸 (pt) | 圆角半径 (pt) | 说明 |
| :--- | :--- | :--- | :--- |
| 主歌词气泡（单行） | H = 64 | `14` | 与封面等高对齐 |
| 主歌词气泡（多行） | H ≥ 98 | `16` | 达气泡上限 `BUBBLE_RADIUS_MAX` |
| 伴唱气泡 | H ≈ 42 | `9` | 次级层级，视觉更收紧 |
| 翻译 / 元信息气泡 | H ≈ 34–36 | `8` | 贴合小字号胶囊感 |
| 桌面端封面 | 64 × 64 | `14` | `COVER_RADIUS` 基准值 |
| 海报卡片封面 | 88 × 88 | `16` | 次线性缩放 |
| Web 专辑墙封面 | 176 × 176 | `21` | `--radius-lg` |
| Web 居中大图封面 | 280 × 280 | `28` | `--radius-xl` / `ARTWORK_RADIUS_MAX` |

## 空间与排版基准

| Token | 数值 (pt) | 用途 |
| :--- | :--- | :--- |
| `COVER_SIZE` | `64` | 桌面端基准封面边长 |
| `COVER_GLOW_PAD` | `26` | 封面 2D 高斯背光外扩留白 |
| `PAD_X` / `PAD_Y` | `14` / `8` | 气泡水平 / 垂直内边距，兼作封面与歌词脊线间距 |
| `RELATED_GAP` | `4` | 原文与翻译、元信息气泡之间间距 |
| `GROUP_GAP` | `10` | 相邻歌词组间距 |
| `EDGE_MARGIN` | `14` | 屏幕边缘安全边距 |
| `META_MAX_WIDTH` | `180` | 封面侧元信息气泡最大宽度 |
| `LINE_HEIGHT_RATIO` | `1.4` | 全局统一行高契约 |

| 层级 | 字号 (pt) |
| :--- | :--- |
| Lead 主歌词 | `29` |
| Backing 伴唱 | `18` |
| Status 状态提示 | `16` |
| Translation 翻译 / Meta Title | `14` |
| Meta Artist | `13` |
| Meta Album | `12.5` |
| Backing Translation | `12` |

## 跨端映射

| 平台 | 唯一真源 / 镜像 |
| :--- | :--- |
| Rust 核心 | `crates/core/src/design.rs` |
| C ABI (FFI) | `AmlyricScene.cover_radius`, `AmlyricSurface.radius`, `amlyric_design_surface_radius`, `amlyric_design_artwork_radius` |
| Windows | `src/app/state.rs`, `src/app/render/bubble.rs`, `src/app/render.rs` |
| macOS | `Layout` (`macos/Sources/AmlyricCore/CoreTypes.swift`), `Surface.radius`, `BubbleWindow.swift` |
| Web | `web/src/render/design.ts`, `web/src/styles.css` (`--radius-*`) |
