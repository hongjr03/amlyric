import CoreGraphics
import AmlyricCore

/// One bubble as the window layer sees it: the shared scene plus the timing
/// the renderer needs for word highlighting.
struct Surface: Equatable {
    let id: String
    let rect: CGRect
    let opacity: CGFloat
    let role: Role
    let tint: RGB
    let mesh: CGFloat
    let content: TextContent?
}
