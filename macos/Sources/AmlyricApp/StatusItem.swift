import AppKit

/// A minimal way to inspect state and quit. The Windows build has no menu at
/// all; a macOS `.accessory` app needs an explicit exit path, so the menu bar
/// item carries only status text and Quit. Pass `--no-status-item` to hide it.
final class StatusBarController {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let detail = NSMenuItem(title: "amlyric", action: nil, keyEquivalent: "")
    private let quitTarget: ClosureTarget
    private let hintTarget: ClosureTarget

    init(quit: @escaping () -> Void, hint: @escaping () -> Void) {
        quitTarget = ClosureTarget(quit)
        hintTarget = ClosureTarget(hint)
        if let button = item.button {
            button.title = "♫"
            button.toolTip = "amlyric"
        }
        let menu = NSMenu()
        detail.isEnabled = false
        menu.addItem(detail)
        let hintItem = NSMenuItem(title: "歌词没有出现？", action: #selector(ClosureTarget.run),
                                  keyEquivalent: "")
        hintItem.target = hintTarget
        menu.addItem(hintItem)
        menu.addItem(.separator())
        let quitItem = NSMenuItem(title: "退出 amlyric", action: #selector(ClosureTarget.run),
                                  keyEquivalent: "q")
        quitItem.target = quitTarget
        menu.addItem(quitItem)
        item.menu = menu
    }

    func update(_ text: String) {
        detail.title = text
        item.button?.toolTip = text
    }
}

private final class ClosureTarget: NSObject {
    private let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func run() { action() }
}
