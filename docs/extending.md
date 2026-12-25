# 扩展开发指南

本文说明如何在不修改渲染主循环与核心布局引擎的前提下，为 `amlyric` 接入新的**播放器**、**歌词源/格式**、**封面源**与**音频匹配器**。

## 1. 接入新的播放器（Windows / Rust）

1. 在 `crates/playback/src/` 中新建适配器文件（例如 `my_player.rs`，遵循“文件名 + 同名子目录、不用 `mod.rs`”约定），实现 [`PlayerProvider`](../crates/playback/src/provider.rs)：
   - `id(&self) -> &'static str`：返回稳定机器标识（如 `"my_player"`）。
   - `display_name(&self) -> &'static str`：返回展示名称（用于等待提示与诊断输出）。
   - `poll(&mut self) -> PlayerEvent`：返回 `Snapshot(Box<PlayerSnapshot>)`、`NoItem`、`Transition` 或 `Unavailable(String)`。
   - `PlayerSnapshot.track_key` 应由播放器命名空间加曲目唯一 ID 组成，避免切歌依赖元数据比较。
2. 如需对该播放器做 WASAPI 进程级频谱分析，在 `crates/audio/src/lib.rs` 中实现 `ProcessMatcher`（`matches_exe_name` 与 `matches_image_path`），并可用 `AnyMatcher` 组合多个匹配器。
3. 在组合根 [src/app.rs](../src/app.rs) 中将新播放器加入传递给 `playback::spawn_with` 的列表，并将对应匹配器传入 `Meter::with_matcher`。

> 说明：`Coordinator` 按列表顺序选择第一个返回 `Snapshot` 的播放器；当仅注册单个播放器时，空闲文案为“等待 {display_name}”，注册多个时为“等待播放器”。

## 2. 接入新的歌词源

实现 `crates/playback/src/provider.rs` 中的 `LyricsProvider`：

- `id(&self) -> &'static str`：稳定提供方标识。
- `poll(&mut self, query: &LyricQuery<'_>, now: Instant) -> Option<ResolvedLyrics>`：根据 `query`（`player_id` / `track_key` / `song_id` / 元数据 / 时长）查找并解析歌词，返回 `ResolvedLyrics { lyrics, source, provider_id }`。
  - 内部应自行做好重试退避或缓存，避免每 250ms 重复扫描磁盘。
- `reset(&mut self)`：切歌或播放器断开时清理内部状态。
- 在 `src/app.rs` 中按优先级顺序传入 `playback::spawn_with`。播放器快照自带的 `embedded_lyrics` 始终优先于所有外部 `LyricsProvider`。

## 3. 新增歌词格式

1. 在 `crates/core/src/` 中新增纯平台无关解析模块（参考 [lrc.rs](../crates/core/src/lrc.rs)），返回满足 `Lyrics::is_valid()` 的 `Option<Lyrics>`。
2. 在 `crates/core/src/lib.rs` 中为 `LyricsFormat` 增加变体并接入 `parse_format`。
3. 如需暴露给 macOS Swift，在 `crates/ffi/src/lib.rs` 增加 `AMLYRIC_FORMAT_*` 常量并在 `amlyric_lyrics_parse_format` 中分发，然后重新生成头文件：

```powershell
$env:AMLYRIC_UPDATE_HEADER="1"
cargo test -p amlyric-ffi
Remove-Item Env:AMLYRIC_UPDATE_HEADER
```

## 4. 接入新的封面源

- 若播放器直接提供本地图片路径或内存字节，优先直接构造 `ArtworkRef::FilePath(path)` 或 `ArtworkRef::InlineBytes { sha256, bytes }`，`DefaultArtworkProvider` 已内置支持（上限 4 MiB）。
- 若需读取新的私有本地资源格式，实现 `src/artwork.rs` 中的 `ArtworkProvider` 并在创建 `Artwork::with_provider` 时注入。

## 5. macOS 端扩展

- **播放器**：实现 `MusicSource` 协议（`macos/Sources/AmlyricCore/MusicSource.swift`）并传入 `PlaybackController`。
- **歌词源**：实现 `LyricProvider` 协议（`macos/Sources/AmlyricCore/LyricProvider.swift`），通过 `PlaybackController(source:lyricProviders:)` 按优先级注入（`ClientCache` 已遵循该协议）。
- **音频采集**：创建 `MusicAudioTap(bundleIdentifiers: [...])` 指定目标应用的 Bundle ID 列表。
