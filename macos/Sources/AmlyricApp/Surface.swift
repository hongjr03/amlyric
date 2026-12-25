import CoreGraphics
import AmlyricCore

/// One bubble as the window layer sees it: the shared scene plus the timing
/// the renderer needs for word highlighting.
struct Surface: Equatable {
    let id: String
    let rect: CGRect
    let radius: CGFloat
    let opacity: CGFloat
    let role: Role
    let tint: RGB
    let mesh: CGFloat
    let content: TextContent?

    init(id: String, rect: CGRect, radius: CGFloat? = nil, opacity: CGFloat,
         role: Role, tint: RGB, mesh: CGFloat, content: TextContent?) {
        self.id = id
        self.rect = rect
        self.radius = radius ?? Layout.surfaceRadius(size: rect.size)
        self.opacity = opacity
        self.role = role
        self.tint = tint
        self.mesh = mesh
        self.content = content
    }
}
