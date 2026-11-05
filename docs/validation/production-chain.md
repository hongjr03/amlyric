# 正式链路首版验证

最新界面行为与验证见[固定窗口和主伴唱层级](fixed-layout.md)，音频分频见[spectrum.md](spectrum.md)。本页保留下方历史链路记录。

**后续状态已变化：** 时间采集实验出现 `frida-agent.dll` 崩溃，自动注入已暂停，自动 SMTC 降级与手动延迟调整已移除。随后应用改为[进程外只读模型](../research/native-external-reader.md)，已恢复原生身份和歌词读取。下文是此前注入版的短时验证，不能视为当前默认行为或长期稳定性证明。崩溃经过见[本轮结果](../research/native-time-current.md)，当前实测见[external-reader.json](./external-reader.json)。

构建命令：`cargo build --locked`。测试：`cargo test --locked --all-targets`（主程序 43 项、示例引入模块 24 项），`cargo clippy --locked --all-targets -- -D warnings`，以及 Python bridge 的 4 项隔离生命周期测试，均通过。

[production-chain.json](./production-chain.json)记录实际 UTC 时间及摘要；对应 JSONL 保留选定身份、状态和结构字段，不保留歌词正文或凭据。

- [原生链路](./native-chain.jsonl)：正式 `amlyric status --seconds 8`，16 份输出。初始化后来自 native，`AdamId=1750307080`、队列项 `21570`、39 行、243 个 timed unit、Word 质量，暂停位置 `177283ms`。桥接正常退出。
- [回退链路](./fallback-chain.jsonl)：设置 `AMLYRIC_DISABLE_NATIVE` 后运行 4 秒，输出明确为 `smtc_fallback`。窗口内仍在目录匹配，**没有把它算作歌词请求成功**。
- [之前](./before-chain.jsonl)与[之后](./after-chain.jsonl)：独立 SMTC 观察均为《Please Please Please》、status=5、位置 `177000ms`，原更新时间不变。SMTC 的整数秒位置仅用于独立状态比较，不是原生精度验收。
- 在线 `amlyric probe 1736268194`：账号 HTTP 200，`/syllable-lyrics` 返回 22515 字节 TTML，解析为 44 行、375 个 timed unit、Word 质量。该诊断没有输出歌词正文、token 或账户内容。

本轮实现验证没有发送播放控制。它证明当前暂停歌曲的正式读取与逐字数据链路可用，以及桥接模式可以明确回退；没有证明播放中的可听同步误差、长期稳定性、切歌/seek 的实际引擎行为或关闭 Apple Music UI 后的生命周期。当前生产时钟仍使用客户端缓存位置的本地插值，不包含研究中的 AVFoundation/Agent 时钟 hook。
