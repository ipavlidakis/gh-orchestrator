import AppKit

@_cdecl("gh_viewer_supports_toolbar_glass")
func gh_viewer_supports_toolbar_glass(_ id: UInt64) -> Bool {
#if compiler(>=6.2)
    MainActor.assumeIsolated {
        guard #available(macOS 26.0, *) else { return false }
        return ViewerMount.mounts[id]?.root != nil
            && !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
    }
#else
    // Xcode 16 builds against the macOS 15 SDK, which has no glass view.
    false
#endif
}

@_cdecl("gh_viewer_layout_toolbar_glass")
func gh_viewer_layout_toolbar_glass(
    _ id: UInt64, _ leading: Bool, _ x: Double, _ y: Double,
    _ width: Double, _ height: Double, _ variant: UInt8
) {
#if compiler(>=6.2)
    MainActor.assumeIsolated {
        guard #available(macOS 26.0, *), let mount = ViewerMount.mounts[id],
              let root = mount.root else { return }
        let key = leading ? 0 : 1
        let existing = mount.toolbarGlass[key] as? ViewerToolbarGlass
        guard width > 0, height > 0, gh_viewer_supports_toolbar_glass(id) else {
            mount.toolbarGlass.removeValue(forKey: key)?.removeFromSuperview()
            return
        }
        let glass = existing ?? ViewerToolbarGlass()
        let origin = root.isFlipped ? y : root.bounds.height - y - height
        let frame = NSRect(x: x, y: origin, width: width, height: height).insetBy(dx: 3, dy: 3)
        if glass.frame != frame { glass.frame = frame }
        glass.apply(leading: leading, variant: variant)
        if existing == nil {
            mount.toolbarGlass[key] = glass
            root.addSubview(glass, positioned: .above, relativeTo: nil)
        }
    }
#endif
}

#if compiler(>=6.2)
/// The chrome paint layer follows GPUI's control bounds. Input, accessible names,
/// toggle semantics, focus and tooltip delivery stay with the underlying controls.
@available(macOS 26.0, *)
@MainActor
private final class ViewerToolbarGlass: NSGlassEffectView {
    private var variant: UInt8?
    private var icons: [NSImageView] = []

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [] }

    func apply(leading: Bool, variant: UInt8) {
        guard self.variant != variant else { return }
        self.variant = variant
        let symbols = leading
            ? ["sidebar.left"]
            : ["arrow.clockwise", "arrow.up.right.square"] + (variant == 1 ? ["gearshape"] : [])
        let content = NSView()
        icons = symbols.map { symbol in
            let icon = NSImageView()
            icon.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 20, weight: .medium))
            icon.contentTintColor = leading && variant == 1 ? .controlAccentColor : .labelColor
            icon.imageScaling = .scaleNone
            content.addSubview(icon)
            return icon
        }
        cornerRadius = 14
        contentView = content
        needsLayout = true
    }

    override func layout() {
        super.layout()
        guard let contentView, !icons.isEmpty else { return }
        let first = contentView.bounds.minX + 15
        let last = contentView.bounds.maxX - 15
        for (index, icon) in icons.enumerated() {
            let center = icons.count == 1 ? contentView.bounds.midX
                : first + (last - first) * CGFloat(index) / CGFloat(icons.count - 1)
            icon.frame = NSRect(x: center - 15, y: contentView.bounds.minY, width: 30, height: contentView.bounds.height)
        }
    }
}
#endif
