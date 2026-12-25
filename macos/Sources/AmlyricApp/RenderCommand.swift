import AppKit
import CoreGraphics
import AmlyricCore

/// `amlyric render [path]`: offscreen raster of the real `BubbleView`s.
/// Equivalent to the Windows build's `visual_fixture`, but needs no live
/// desktop, Apple Events or screen-recording permission.
enum RenderCommand {
    static func run(path: String) {
        let environment = ProcessInfo.processInfo.environment
        // A live cover gives a much more representative palette. Opt-in so
        // the command still works without Apple Events authorisation.
        let live = ProcessInfo.processInfo.environment["AMLYRIC_RENDER_LIVE_COVER"] == "1"
        let coverData = (live ? AppleScriptMusicSource().artworkData() : nil) ?? gradientPNG()
        let decoded = CoverImage.decode(coverData)
        guard let background = Background() else {
            fputs("背景初始化失败\n", stderr)
            return
        }
        background.setCover(rgba: decoded.rgba128)
        var now = nowSeconds()
        for _ in 0..<40 {
            now += 0.05
            background.advance(now: now, level: 0.45, audio: nil, playing: true)
        }
        guard let data = background.render(columns: MeshRenderer.meshColumns,
                                           rows: MeshRenderer.meshRows),
              let fieldImage = MeshRenderer.image(data, width: MeshRenderer.meshColumns,
                                                  height: MeshRenderer.meshRows) else {
            fputs("aurora 渲染失败\n", stderr)
            return
        }
        let glowImage = background.renderCoverGlow(
            side: MeshRenderer.coverGlowSide, hasCover: decoded.image != nil
        ).flatMap {
            MeshRenderer.image($0, width: MeshRenderer.coverGlowSide,
                               height: MeshRenderer.coverGlowSide)
        }

        let bubbleHeight = Double(environment["AMLYRIC_RENDER_HEIGHT"] ?? "64") ?? 64
        let coverRect = CGRect(x: Layout.COVER_GLOW_PAD, y: Layout.COVER_GLOW_PAD,
                               width: 64, height: 64)
        let bubbleRect = CGRect(x: coverRect.maxX + Layout.HORIZONTAL, y: Layout.COVER_GLOW_PAD,
                                width: 400, height: bubbleHeight)
        let field = MeshRenderer.fieldRect(cover: coverRect)

        let parent = FlippedView(frame: NSRect(x: 0, y: 0,
                                               width: bubbleRect.maxX + 16,
                                               height: max(coverRect.maxY, bubbleRect.maxY) + Layout.COVER_GLOW_PAD))
        let coverView = BubbleView()
        let paddedCover = coverRect.insetBy(dx: -Layout.COVER_GLOW_PAD, dy: -Layout.COVER_GLOW_PAD)
        coverView.frame = NSRect(x: paddedCover.minX, y: paddedCover.minY,
                                 width: paddedCover.width, height: paddedCover.height)
        coverView.render(
            surface: Surface(id: "cover", rect: coverRect,
                             radius: Layout.artworkRadius(side: coverRect.width),
                             opacity: 1, role: .status,
                             tint: .white, mesh: 1, content: nil),
            fieldImage: nil, field: field, coverImage: decoded.image, isCover: true,
            coverGlowImage: glowImage)
        parent.addSubview(coverView)

        // Diagnostics: `AMLYRIC_RENDER_TEXT` / `AMLYRIC_RENDER_SUNG` reproduce a
        // real lyric line offscreen without capturing the screen.
        let text = environment["AMLYRIC_RENDER_TEXT"] ?? "沿着灯火 慢慢走向远方"
        let sung = Double(environment["AMLYRIC_RENDER_SUNG"] ?? "6") ?? 6
        let content = TextContent(string: text, size: 29, bold: true,
                                  role: .lead, sungUnits: sung, right: false,
                                  hant: environment["AMLYRIC_RENDER_HANT"] == "1",
                                  maxWidth: 372)
        let lead = BubbleView()
        lead.frame = NSRect(x: bubbleRect.minX, y: bubbleRect.minY,
                            width: bubbleRect.width, height: bubbleRect.height)
        lead.render(
            surface: Surface(id: "lead:original", rect: bubbleRect, opacity: 1,
                             role: .lead, tint: .white, mesh: 1, content: content),
            fieldImage: fieldImage, field: field, coverImage: nil, isCover: false)
        parent.addSubview(lead)

        guard let rep = parent.bitmapImageRepForCachingDisplay(in: parent.bounds),
              let png = {
                  parent.cacheDisplay(in: parent.bounds, to: rep)
                  return rep.representation(using: .png, properties: [:])
              }() else {
            fputs("离屏渲染失败\n", stderr)
            return
        }
        do {
            try png.write(to: URL(fileURLWithPath: path))
            FileHandle.standardOutput.write(Data("rendered \(path)\n".utf8))
            // Also dump the shared field texture itself for visual debugging.
            let meshPath = (path as NSString).deletingPathExtension + "-mesh.png"
            autoreleasepool {
                let meshRep = NSBitmapImageRep(cgImage: fieldImage)
                if let meshPNG = meshRep.representation(using: .png, properties: [:]) {
                    try? meshPNG.write(to: URL(fileURLWithPath: meshPath))
                }
            }
        } catch {
            fputs("写入失败: \(error)\n", stderr)
        }
    }

    private final class FlippedView: NSView {
        override var isFlipped: Bool { true }
        override func draw(_ rect: NSRect) {
            NSColor(calibratedWhite: 0.13, alpha: 1).setFill()
            bounds.fill()
        }
    }

    private static func gradientPNG() -> Data {
        let image = NSImage(size: NSSize(width: 128, height: 128))
        image.lockFocus()
        for y in 0..<128 {
            for x in 0..<128 {
                NSColor(calibratedRed: CGFloat(50 + x) / 255,
                        green: CGFloat(35 + y) / 255,
                        blue: CGFloat(90 + x / 2) / 255, alpha: 1).setFill()
                NSRect(x: x, y: y, width: 1, height: 1).fill()
            }
        }
        image.unlockFocus()
        guard let tiff = image.tiffRepresentation,
              let rep = NSBitmapImageRep(data: tiff),
              let png = rep.representation(using: .png, properties: [:]) else { return Data() }
        return png
    }
}
