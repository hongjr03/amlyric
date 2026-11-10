import AppKit
import AmlyricCore

enum AppMode {
    case live
    case demo
    case pipeline
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private let mode: AppMode
    private let showStatusItem: Bool
    private let showDock: Bool
    private let previousFrontmost: NSRunningApplication?
    private var overlay: OverlayController?
    private var playback: PlaybackController?
    private var statusItem: StatusBarController?

    init(mode: AppMode, showStatusItem: Bool, showDock: Bool,
         previousFrontmost: NSRunningApplication?) {
        self.mode = mode
        self.showStatusItem = showStatusItem
        self.showDock = showDock
        self.previousFrontmost = previousFrontmost
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if showDock {
            NSApp.setActivationPolicy(.regular)
            NSApp.applicationIconImage = Self.dockIcon()
            // LaunchServices activates a regular app on launch; give the
            // previously focused app its frontmost status back. Every bubble
            // is still a .nonactivatingPanel, so the overlay never steals
            // focus during normal use.
            if let previous = previousFrontmost,
               previous.processIdentifier != ProcessInfo.processInfo.processIdentifier {
                previous.activate(options: [])
            }
        } else {
            NSApp.setActivationPolicy(.accessory)
        }
        let controller = OverlayController()
        overlay = controller
        if showStatusItem {
            let item = StatusBarController(
                hidden: controller.isManuallyHidden,
                hideInFullScreen: controller.hidesInFullScreen,
                refresh: { [weak controller] in
                    (controller?.isManuallyHidden ?? false,
                     controller?.hidesInFullScreen ?? true)
                },
                quit: { NSApp.terminate(nil) },
                hint: {
                let alert = NSAlert()
                alert.messageText = "让「音乐」准备歌词"
                alert.informativeText = """
                悬浮窗只读「音乐」自己已经抓取的歌词资产，不联网、不登录、不改动客户端界面。
                请在「音乐」里打开「窗口 → 歌词」（或全屏播放器的歌词视图）；之后每首歌的逐字歌词会由客户端写入它自己的缓存，这里会自动显示。
                """
                alert.addButton(withTitle: "好")
                alert.runModal()
            },
            toggleHidden: { [weak controller] in controller?.toggleManuallyHidden() },
            toggleFullScreen: { [weak controller] in controller?.toggleHideInFullScreen() })
            statusItem = item
            controller.onStatus = { text in item.update(text) }
            item.update(controller.statusDescription)
        }
        controller.start()

        switch mode {
        case .live, .pipeline:
            let worker: PlaybackController
            if mode == .live {
                worker = PlaybackController(source: AppleScriptMusicSource())
            } else {
                worker = Demo.makeController()
            }
            playback = worker
            worker.onState = { [weak controller] state in controller?.state = state }
            worker.start()
        case .demo:
            controller.state = Demo.state()
        }

        // Diagnostic hook: window and content-view geometry. `AMLYRIC_DUMP_PNG`
        // writes each bubble's own raster; this prints the boxes it is drawn in.
        if ProcessInfo.processInfo.environment["AMLYRIC_DUMP_FRAMES"] != nil {
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak controller] in
                guard let controller else { return }
                for line in controller.debugGeometry() {
                    FileHandle.standardOutput.write(Data((line + "\n").utf8))
                }
            }
        }

        // Diagnostic hook: simulate one drag and report the window frames,
        // since synthetic HID mouse events need Accessibility permission.
        if let spec = ProcessInfo.processInfo.environment["AMLYRIC_TEST_DRAG"] {
            let parts = spec.split(separator: ",").compactMap { Double($0) }
            if parts.count == 2 {
                let (dx, dy) = (CGFloat(parts[0]), CGFloat(parts[1]))
                DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak controller] in
                    guard let controller else { return }
                    let before = controller.debugFrames()
                    controller.debugDrag(dx: dx, dy: dy)
                    let after = controller.debugFrames()
                    let fmt = { (frames: [NSRect]) -> String in
                        frames.map { "(\(Int($0.minX)),\(Int($0.minY)))" }.joined(separator: " ") }
                    FileHandle.standardOutput.write(Data("DRAGSIM before [\(fmt(before))] after [\(fmt(after))]\n".utf8))
                }
            }
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        playback?.stop()
        overlay?.stop()
    }

    /// A small rounded bubble with two lyric lines, drawn at runtime so no
    /// icon asset or asset catalogue is needed.
    private static func dockIcon() -> NSImage {
        let image = NSImage(size: NSSize(width: 128, height: 128))
        image.lockFocus()
        let outer = NSRect(x: 8, y: 8, width: 112, height: 112)
        NSColor(calibratedRed: 0.10, green: 0.11, blue: 0.13, alpha: 1).setFill()
        NSBezierPath(roundedRect: outer, xRadius: 24, yRadius: 24).fill()
        NSColor(calibratedRed: 0.92, green: 0.90, blue: 0.86, alpha: 1).setFill()
        NSBezierPath(roundedRect: NSRect(x: 24, y: 66, width: 80, height: 11),
                     xRadius: 5.5, yRadius: 5.5).fill()
        NSColor(calibratedRed: 0.62, green: 0.66, blue: 0.64, alpha: 1).setFill()
        NSBezierPath(roundedRect: NSRect(x: 24, y: 46, width: 58, height: 11),
                     xRadius: 5.5, yRadius: 5.5).fill()
        image.unlockFocus()
        return image
    }
}
