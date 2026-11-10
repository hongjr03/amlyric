import AppKit
import CoreGraphics
import CoreText

/// Places the laid-out lyric string inside its bubble.
///
/// Two passes, exactly like the Windows build: the dim copy is always drawn
/// whole, then a bright copy is revealed by a clip that grows only as far as the
/// real TTML timings have progressed. A character therefore switches over at its
/// own onset and the wipe crosses the active character, instead of every
/// character fading on its own colour ramp.
///
/// The layout width is the wrap width the shared core measured with, never the
/// window width, and the block is laid out in an unbounded path so the
/// typesetter can never drop the last row for lack of a fractional point of
/// height. Both were ways for a three-line lyric to lose its third line.
///
/// This is a separate, testable type because vertical centring is the one place
/// where AppKit's line-box metrics and what the eye sees disagree. It is used by
/// both the real bubble view and the offscreen pixel checks.
public enum TextRenderer {
    public static func draw(_ content: TextContent, tint: RGB, in bounds: CGRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let dim = TextStyle.attributes(content, with: TextStyle.plain(content: content))
        let layout = TextLayout(attributed: dim, content: content, bounds: bounds)

        context.saveGState()
        layout.enterTextSpace(context)
        // Rows align inside the widest row, so the dim pass needs the same
        // alignment shift the wipe uses. Applying it to one pass only is what
        // made the bright copy sit a few points to the side of the dim one.
        context.translateBy(x: layout.shift, y: 0)
        CTFrameDraw(layout.frame, context)
        context.restoreGState()

        guard layout.isTimed, content.sungUnits > 0 else { return }
        let bright = TextStyle.attributes(
            content, with: TextStyle.bright(content: content, tint: tint))
        let wipe = TextLayout(attributed: bright, content: content, bounds: bounds)
        for sung in wipe.sungLines(units: content.sungUnits) {
            // The clip is installed in flipped view coordinates: a clip set up
            // inside the text space does not survive the extra flip on every
            // supported macOS version.
            context.saveGState()
            context.clip(to: wipe.viewRect(sung.clip))
            wipe.enterTextSpace(context)
            context.translateBy(x: sung.origin.x, y: sung.origin.y)
            CTLineDraw(sung.line, context)
            context.restoreGState()
        }
    }

    /// Where the text block starts, for the trace diagnostic.
    public static func textOrigin(_ content: TextContent, in bounds: CGRect) -> CGPoint {
        let dim = TextStyle.attributes(content, with: TextStyle.plain(content: content))
        let layout = TextLayout(attributed: dim, content: content, bounds: bounds)
        return CGPoint(x: layout.originX + layout.shift,
                       y: layout.mirror - (layout.top ?? 0))
    }

    /// The sung clip rectangles in bubble coordinates, for checks. Empty when
    /// the surface has no timed highlight (translation, status, unsung).
    public static func highlightRects(_ content: TextContent, in bounds: CGRect) -> [CGRect] {
        let dim = TextStyle.attributes(content, with: TextStyle.plain(content: content))
        let layout = TextLayout(attributed: dim, content: content, bounds: bounds)
        guard layout.isTimed, content.sungUnits > 0 else { return [] }
        return layout.sungLines(units: content.sungUnits).map { layout.viewRect($0.clip) }
    }
}

/// One CoreText layout of a lyric string, shared by the dim pass, the bright
/// pass and the highlight checks so all three agree on wrap, alignment and
/// baseline positions.
struct TextLayout {
    struct SungLine {
        let line: CTLine
        /// Clip rect in CoreText (y-up) space: what the wipe has revealed.
        let clip: CGRect
        let origin: CGPoint
    }

    /// Room the typesetter is given. Any height would do — the block is
    /// measured from the frame itself — as long as it can never run out.
    private static let headroom: CGFloat = 20_000

    let frame: CTFrame
    let isTimed: Bool
    /// Mirror used to map CoreText's y-up space into the flipped bubble view.
    let mirror: CGFloat
    /// Left edge the typesetter used; `CTFrameGetLineOrigins` is relative to it.
    let originX: CGFloat
    /// Absolute CoreText top of the block, mapped through `mirror`.
    let top: CGFloat?
    private let lines: [(line: CTLine, origin: CGPoint)]
    /// Rows are aligned inside the widest row, which is what the core sized the
    /// box from; the wrap itself still uses the core's `maxWidth`.
    let shift: CGFloat

    init(attributed: NSAttributedString, content: TextContent, bounds: CGRect) {
        let inner = max(bounds.width - Layout.HORIZONTAL * 2, 1)
        let width = content.maxWidth > 0 ? max(content.maxWidth, 1) : inner
        let path = CGRect(x: bounds.minX + Layout.HORIZONTAL, y: 0,
                          width: width, height: Self.headroom)
        originX = path.minX
        let framesetter = CTFramesetterCreateWithAttributedString(attributed as CFAttributedString)
        frame = CTFramesetterCreateFrame(
            framesetter, CFRange(location: 0, length: 0), CGPath(rect: path, transform: nil), nil)
        let lines = CTFrameGetLines(frame) as! [CTLine]
        var origins = [CGPoint](repeating: .zero, count: lines.count)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: 0), &origins)
        self.lines = Array(zip(lines, origins))

        // Measure the block the typesetter actually produced, then centre that
        // on the bubble. The rows were already laid out, so this can neither
        // drop a row nor disagree with the drawn wrap. The path starts at y = 0,
        // so a line origin is already an absolute CoreText y.
        var top = -CGFloat.infinity
        var bottom = CGFloat.infinity
        for (index, line) in lines.enumerated() {
            var ascent: CGFloat = 0, descent: CGFloat = 0
            CTLineGetTypographicBounds(line, &ascent, &descent, nil)
            top = max(top, origins[index].y + ascent)
            bottom = min(bottom, origins[index].y - descent)
        }
        let block = max(top - bottom, 1)
        self.top = top
        mirror = bounds.midY - block / 2 + top

        isTimed = content.role == .lead || content.role == .backing
        let widest = lines.reduce(CGFloat(0)) { widest, line in
            max(widest, CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)))
        }
        shift = content.right ? -(width - min(widest, width)) : 0
    }

    /// The bubble view is flipped (y down) while CoreText is y up, so the
    /// context is mirrored about `mirror` before anything is drawn.
    ///
    /// The pen position is reset as well: a layer-backed window reuses its
    /// context, and it is *not* part of the graphics state, so a position left
    /// over from the previous draw shifted the bright copy sideways.
    func enterTextSpace(_ context: CGContext) {
        context.textMatrix = .identity
        context.textPosition = .zero
        context.translateBy(x: 0, y: mirror)
        context.scaleBy(x: 1, y: -1)
    }

    /// CoreText y-up rects to flipped bubble coordinates.
    func viewRect(_ rect: CGRect) -> CGRect {
        CGRect(x: rect.minX, y: mirror - rect.maxY, width: rect.width, height: rect.height)
    }

    /// Mirrors the Windows `highlight_rects`: whole characters that have begun,
    /// plus the fraction of the active character's advance already sung.
    ///
    /// `CTFrameGetLineOrigins` is relative to the frame's path origin, while
    /// `CTFrameDraw` draws at the absolute path position, so both the origin and
    /// the clip are offset by the box before they are used for `CTLineDraw`.
    func sungLines(units: Double) -> [SungLine] {
        var result: [SungLine] = []
        for (line, relative) in lines {
            let range = CTLineGetStringRange(line)
            let start = Double(range.location)
            let end = start + Double(max(range.length, 0))
            let covered = min(max(units, 0), end)
            guard covered > start else { continue }

            let whole = covered.rounded(.down)
            var trailing = CTLineGetOffsetForStringIndex(line, Int(whole), nil)
            let fraction = covered - whole
            if fraction > 0, Int(whole) + 1 <= Int(end) {
                let next = CTLineGetOffsetForStringIndex(line, Int(whole) + 1, nil)
                trailing += (next - trailing) * CGFloat(fraction)
            }
            let leading = CTLineGetOffsetForStringIndex(line, range.location, nil)
            var ascent: CGFloat = 0, descent: CGFloat = 0
            CTLineGetTypographicBounds(line, &ascent, &descent, nil)
            let origin = CGPoint(x: originX + relative.x + shift, y: relative.y)
            // Glyphs may overshoot the typographic bounds slightly; the wipe
            // clip is vertical-only padding and never crosses a line box.
            let clip = CGRect(x: origin.x + leading,
                              y: origin.y - descent - 2,
                              width: max(trailing - leading, 0),
                              height: ascent + descent + 4)
            result.append(SungLine(line: line, clip: clip, origin: origin))
        }
        return result
    }
}
