# 原生时间获取与延迟调整移除

2026-11-03 UTC。**手动延迟调整已完整移除；时间获取有新证据，但注入实验触发了崩溃，当前自动注入已暂停。**

后续已将应用改为[进程外只读 Player 模型](./native-external-reader.md)，恢复原生身份和歌词读取，默认不加载 Frida。下文保留当时的注入研究、故障和暂停处置记录；其中“默认源不可用”描述的是替换实现之前的状态。引擎时间和旧注入崩溃根因仍未解决。

## 时间获取结果

- [CMTime 重试](./2026-11-03-cmtime-recheck/result.json)：《日光(苏打绿版)》播放中，前/中/后进度检查通过、正常 detach，AVFoundation getter 命中为零。
- [客户端事件](./2026-11-03-client-events-playing/result.json)：《变色龙》收到 10 条事件，event id=1000，约每秒一次；初轮 JSON 解码失败。
- [格式核对](./2026-11-03-client-events-decoded/result.json)：确认 HSTRING 是 **十六进制编码的 binary plist**，并非 JSON。捕获 `time.currentTime=166.23899841308594`、`time.duration=209.26699829101562`。只保存允许的时间/身份字段及结构，不保存原始 payload 或其他字段值。
- [同窗口 CMTime](./2026-11-03-cmtime-transition/result.json)与[客户端事件](./2026-11-03-client-events-transition/result.json)：《回车诺比的梦(苏打绿版)》40 秒内 CMTime 零命中；客户端 39 条 event=1000，`currentTime` 从约 25.099s 到 63.969s。目录名沿用 transition，但实际窗口内没有切歌，不能算切歌验证。
- 该 plist 包含 `controls` 和 `time`，**未携带 AdamId 或队列 ID**。`currentTime` 呈 float32 数值特征，约每秒发布；这不是更高精度 CMTime，也不证明它优于现有客户端缓存。不能用邻近时间值将它强行绑定到歌曲。

## 退出与崩溃证据

[最后一轮客户端采样](./2026-11-03-client-events-mapping/result.json)取得 39 条事件、正常移除 hook 和 detach，但 after 独立观察器失败。随后 AppleMusic 和 Agent 都已退出。

Windows Application Error **2026-11-03T05:13:14.0410145Z**，事件 1000 明确记录：

```text
application    AppleMusic.exe
process        580 / 0x244
fault module   frida-agent.dll
exception      0xc0000409
fault offset   0x191a191
```

随后 Windows Error Reporting 事件 1001 为 MoBEX。结构化证据：[Windows 崩溃记录](./2026-11-03-frida-crash.json)。这不是正常退出；不能把 worker 已 detach 当作宿主健康证明。

当时客户端同时存在悬浮窗的原生桥接、身份诊断 session 和播放事件 hook；Agent 也有 CMTime hook。**崩溃与 Frida 注入直接关联，但具体是多 session、hook 卸载/在途回调，还是其他 Frida 生命周期问题，尚未定位。** 这些只是待检验的解释，不是根因结论。本轮未发送暂停、恢复、seek 或切歌控制。没有重启 Apple Music，也没有为了复现再次注入。

现有隔离测试验证字段解析、hash 门禁、释放和 detach 的预期调用，但不能复现真实宿主中的该崩溃。故不声称测试通过等于崩溃已修复。

## 当前处理

- 删除 offset 配置字段、时钟偏移、`Ctrl+Alt+[` / `Ctrl+Alt+]` 注册与处理、界面提示。旧配置中的 offset 字段会被忽略，不再改变歌词时间。
- 默认不启动原生注入。源码保留显式实验开关 `AMLYRIC_ENABLE_EXPERIMENTAL_NATIVE`，供后续受控排查；未重新验证前不推荐启用。
- 悬浮窗不再自动使用 SMTC/search 替代原生读取，源不可用时清空旧身份与歌词，显示“无法读取播放信息”。SMTC 诊断工具仍保留为独立健康观察。
- 更新实验控制器：独立 observer 失败会进入结果与失败判定，不再在保存结果前直接抛异常，也不会把空样本当作暂停保留。
- 修复一次性辅助进程测试的 PID：Windows venv Python 启动器的 Popen PID 可能不同于真正解释器 PID，改由辅助进程报告 `os.getpid()`。该问题只影响辅助测试的附加对象，真实播放器 PID 已由进程枚举取得，不把它解释成 Apple Music 崩溃根因。

当前结论：**能获取某些路径的 CMTime，也能解出另一播放路径的原生时间事件；还不能可靠覆盖并绑定所有当前曲目，且注入稳定性失败。** 生产级引擎时钟接入仍未完成。

收尾时已重新启动悬浮窗，并在该进程中显式禁用原生桥接。随后观察到 Apple Music/Agent 已以新 PID 56300/84752 运行，没有 Python 辅助进程；本轮工具没有启动 Apple Music。[独立健康检查](../validation/after-native-suspended.jsonl)记录《Forever Young》播放位置由 22s 到 23s，说明收尾观察时播放在前进，不代表此前崩溃根因已解决。
