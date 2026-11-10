import AppKit
import AmlyricChecks

let rawArguments = Array(CommandLine.arguments.dropFirst())
let hideStatusItem = rawArguments.contains("--no-status-item")
let backgroundMode = rawArguments.contains("--background")
let arguments = rawArguments.filter { $0 != "--no-status-item" && $0 != "--background" }
// Captured before NSApplication exists: the app that was frontmost before launch.
let previousFrontmost = NSWorkspace.shared.frontmostApplication

func usage() {
    print("""
    用法:
      amlyric                          悬浮歌词窗
      amlyric status [--seconds 8]     只读诊断（身份、状态、歌词结构）
      amlyric audio [--seconds 6]      只读诊断：「音乐」进程音频的三个频段
      amlyric demo                     合成场景预览，不读取「音乐」
      amlyric pipeline                 用固定假源跑完整链路（桌面验证）
      amlyric render [路径]            离屏渲染一张真实气泡预览 PNG
      amlyric cache                    只读审计客户端已缓存的歌词结构
      amlyric selftest                 无需 Xcode 的内置检查
      amlyric help                     显示本说明

    选项:
      --background                     无 Dock 图标、无菜单栏激活（旧行为）
      --no-status-item                 隐藏菜单栏图标（⌘Q 或 Dock 菜单退出）
    """)
}

func invalid() -> Never {
    fputs("未知命令或参数。运行 amlyric help 查看用法。\n", stderr)
    exit(2)
}

/// A second overlay would stack bubbles on top of each other and race on the
/// config file — two copies of the same text at slightly different positions
/// look exactly like "the text is jittering inside the bubble". The lock is a
/// file lock, not a bundle check, so a terminal binary and the .app cannot run
/// as two overlays either. CLI diagnostics never reach here.
var instanceLock: Int32 = -1

func acquireInstanceLock() -> Bool {
    let url = Config.directory().appendingPathComponent("instance.lock")
    let descriptor = open(url.path, O_CREAT | O_RDWR, 0o644)
    guard descriptor >= 0 else { return true }
    guard flock(descriptor, LOCK_EX | LOCK_NB) == 0 else {
        close(descriptor)
        return false
    }
    instanceLock = descriptor
    return true
}

func runWindowApp(_ mode: AppMode) -> Never {
    if ProcessInfo.processInfo.environment["AMLYRIC_ALLOW_MULTIPLE"] == nil,
       !acquireInstanceLock() {
        fputs("amlyric 已在运行；请先退出已有实例（菜单栏「退出 amlyric」）。\n", stderr)
        exit(0)
    }
    let app = NSApplication.shared
    // NSApplication.delegate is weak: keep a strong reference for the whole
    // run loop, otherwise applicationDidFinishLaunching is never delivered.
    let delegate = AppDelegate(mode: mode, showStatusItem: !hideStatusItem,
                               showDock: !backgroundMode,
                               previousFrontmost: previousFrontmost)
    app.delegate = delegate
    withExtendedLifetime(delegate) { app.run() }
    exit(0)
}

switch arguments.first {
case "selftest":
    let results = Checks.runAll()
    for result in results {
        if result.passed { print("ok   \(result.name)") }
        else { print("FAIL \(result.name): \(result.failure ?? "")") }
    }
    let failed = results.filter { !$0.passed }.count
    print("\(results.count - failed)/\(results.count) checks passed")
    exit(failed == 0 ? 0 : 1)

case "status":
    let rest = Array(arguments.dropFirst())
    let seconds: Int
    if rest.isEmpty {
        seconds = 8
    } else if rest.count == 2, rest[0] == "--seconds",
              let value = Int(rest[1]), (1...120).contains(value) {
        seconds = value
    } else {
        invalid()
    }
    StatusCommand.run(seconds: seconds)

case "audio":
    // `--pid <pid>` is diagnostic only: tap another process instead of 「音乐」.
    var seconds = 6
    var pid: pid_t?
    var rest = Array(arguments.dropFirst())
    while let flag = rest.first {
        rest.removeFirst()
        guard let value = rest.first, let number = Int(value) else { invalid() }
        rest.removeFirst()
        switch flag {
        case "--seconds" where (1...120).contains(number):
            seconds = number
        case "--pid" where number > 0:
            pid = pid_t(number)
        default:
            invalid()
        }
    }
    AudioCommand.run(seconds: seconds, pid: pid)

case "cache":
    CacheCommand.run()

case "render":
    RenderCommand.run(path: arguments.dropFirst().first ?? "/tmp/amlyric-preview.png")

case "display":
    let resolver = DisplayResolver(savedAnchor: Config.load().anchor)
    let payload: [String: Any] = [
        "screens": NSScreen.screens.map { [
            "frame": "\($0.frame)", "visible": "\($0.visibleFrame)",
        ] },
        "anchor_global": [resolver.anchorGlobal.x, resolver.anchorGlobal.y],
        "selected_screen": resolver.screen().map { "\($0.frame)" } as Any? ?? NSNull(),
        "visible": "\(resolver.visible)",
        "area": "\(resolver.area)",
        "local_anchor": "\(resolver.localAnchor)",
    ]
    if let data = try? JSONSerialization.data(withJSONObject: payload,
                                             options: [.sortedKeys, .prettyPrinted]),
       let text = String(data: data, encoding: .utf8) {
        FileHandle.standardOutput.write(Data((text + "\n").utf8))
    }

case "help", "-h", "--help":
    usage()

case "pipeline":
    runWindowApp(.pipeline)

case "demo":
    runWindowApp(.demo)

case nil:
    runWindowApp(.live)

default:
    invalid()
}
