import AppKit

/// A minimal way to inspect state and quit. The Windows build has no menu at
/// all; a macOS `.accessory` app needs an explicit exit path, so the menu bar
/// item carries only status text and Quit. Pass `--no-status-item` to hide it.
final class StatusBarController {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let detail = NSMenuItem(title: "amlyric", action: nil, keyEquivalent: "")
    private let quitTarget: ClosureTarget
    private let hintTarget: ClosureTarget
    private let hideTarget: ClosureTarget
    private let gameTarget: ClosureTarget
    private let hideItem = NSMenuItem(title: "隐藏悬浮窗", action: nil, keyEquivalent: "")
    private let gameItem = NSMenuItem(title: "全屏应用时自动隐藏", action: nil, keyEquivalent: "")
    private let refresh: () -> (hidden: Bool, hideInFullScreen: Bool)

    init(hidden: Bool, hideInFullScreen: Bool,
         refresh: @escaping () -> (hidden: Bool, hideInFullScreen: Bool),
         quit: @escaping () -> Void, hint: @escaping () -> Void,
         toggleHidden: @escaping () -> Void, toggleFullScreen: @escaping () -> Void) {
        self.refresh = refresh
        quitTarget = ClosureTarget(quit)
        hintTarget = ClosureTarget(hint)
        hideTarget = ClosureTarget(toggleHidden)
        gameTarget = ClosureTarget(toggleFullScreen)
        if let button = item.button {
            button.title = "♫"
            button.toolTip = "amlyric"
        }
        let menu = NSMenu()
        detail.isEnabled = false
        menu.addItem(detail)
        menu.addItem(.separator())
        hideItem.action = #selector(ClosureTarget.run)
        hideItem.target = hideTarget
        menu.addItem(hideItem)
        gameItem.action = #selector(ClosureTarget.run)
        gameItem.target = gameTarget
        gameItem.state = hideInFullScreen ? .on : .off
        menu.addItem(gameItem)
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
        menu.delegate = menuDelegate
        menuDelegate.willOpen = { [weak self] in self?.refreshItems() }
    }

    private let menuDelegate = MenuDelegate()

    func update(_ text: String) {
        detail.title = text
        item.button?.toolTip = text
        refreshItems()
    }

    /// Refreshes the two checkable items; menus do not redraw themselves.
    func refreshItems() {
        let state = refresh()
        hideItem.title = state.hidden ? "显示悬浮窗" : "隐藏悬浮窗"
        gameItem.state = state.hideInFullScreen ? .on : .off
    }
}

private final class MenuDelegate: NSObject, NSMenuDelegate {
    var willOpen: (() -> Void)?
    func menuWillOpen(_ menu: NSMenu) { willOpen?() }
}

private final class ClosureTarget: NSObject {
    private let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func run() { action() }
}
